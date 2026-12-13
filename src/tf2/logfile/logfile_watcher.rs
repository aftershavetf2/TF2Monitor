use super::line_parser::LogLineParser;
use crate::appbus::{AppBus, LogFileStatus};
use crate::config::{LOGFILE_FILE_NOT_EXIST_DELAY, LOGFILE_LOOP_DELAY};
use crate::models::app_settings::AppSettings;
use fs_err as fs;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::mpsc;
use std::thread;

/// Start the logfile watcher thread to run in the background
pub fn start(
    settings: &AppSettings,
    bus: &Arc<Mutex<AppBus>>,
    stop: mpsc::Receiver<()>,
) -> thread::JoinHandle<()> {
    let mut watcher = LogfileWatcher {
        path: resolve_log_path(&settings.log_filename, std::env::home_dir().as_deref()),
        status: None,
        last_pos: 0,
        bus: Arc::clone(bus),
    };

    thread::spawn(move || watcher.run(stop))
}

fn resolve_log_path(filename: &str, home: Option<&Path>) -> PathBuf {
    match (Path::new(filename).strip_prefix("~"), home) {
        (Ok(relative_path), Some(home)) => home.join(relative_path),
        _ => PathBuf::from(filename),
    }
}

struct LogfileWatcher {
    path: PathBuf,
    status: Option<LogFileStatus>,
    last_pos: u64,

    bus: Arc<Mutex<AppBus>>,
}

impl LogfileWatcher {
    fn run(&mut self, stop: mpsc::Receiver<()>) {
        let parser = LogLineParser::default();
        log::info!("Monitoring TF2 console log at {}", self.path.display());

        // Skip old events only when we can open the log at startup.
        match self.open_log() {
            Ok((_, length)) => {
                self.last_pos = length;
                self.set_status(LogFileStatus::Reading);
            }
            Err(error) => self.report_read_error(error),
        }

        loop {
            let delay = if self.status == Some(LogFileStatus::Missing) {
                LOGFILE_FILE_NOT_EXIST_DELAY
            } else {
                LOGFILE_LOOP_DELAY
            };
            if !matches!(
                stop.recv_timeout(delay),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                break;
            }
            self.process_new_data(&parser);
        }
        self.process_new_data(&parser);
    }

    fn process_new_data(&mut self, parser: &LogLineParser) {
        let data = match self.read_new_data() {
            Ok(data) => data,
            Err(error) => {
                self.report_read_error(error);
                return;
            }
        };
        self.set_status(LogFileStatus::Reading);
        for event in data.lines().filter_map(|line| parser.parse_event(line)) {
            self.bus.lock().unwrap().send_logline(event);
        }
    }

    fn set_status(&mut self, status: LogFileStatus) {
        if self.status != Some(status) {
            self.status = Some(status);
            self.bus.lock().unwrap().logfile_status = Some((self.path.clone(), status));
        }
    }

    fn report_read_error(&mut self, error: io::Error) {
        let status = if error.kind() == io::ErrorKind::NotFound {
            self.last_pos = 0;
            LogFileStatus::Missing
        } else {
            LogFileStatus::Unreadable
        };
        if self.status != Some(status) {
            log::warn!(
                "Could not read the TF2 console log at {}. {error}",
                self.path.display()
            );
        }
        self.set_status(status);
    }

    fn open_log(&self) -> io::Result<(fs::File, u64)> {
        // Reject directories and special files before opening the log.
        if !fs::metadata(&self.path)?.is_file() {
            return Err(io::Error::other(
                "The log path must point to a regular file.",
            ));
        }
        let file = fs::File::open(&self.path)?;
        let len = file.metadata()?.len();
        Ok((file, len))
    }

    fn read_new_data(&mut self) -> io::Result<String> {
        let (mut file, file_len) = self.open_log()?;

        if file_len == self.last_pos {
            return Ok(String::new());
        }

        // File was truncated, start from beginning
        if file_len < self.last_pos {
            log::info!("TF2 console.log file was truncated, starting from beginning.");
            self.last_pos = 0;
        }

        // Seek to the position we last read from
        file.seek(SeekFrom::Start(self.last_pos))?;

        // Read the portion of the file that is new
        let buf_size = (file_len - self.last_pos) as usize;
        let mut buf: Vec<u8> = vec![0; buf_size];
        file.read_exact(&mut buf)?;

        let complete = buf
            .iter()
            .rposition(|&byte| byte == b'\n')
            .map_or(0, |index| index + 1);
        self.last_pos += complete as u64;
        Ok(String::from_utf8_lossy(&buf[..complete]).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expanded_console_log_path_reports_missing_unreadable_and_reading() {
        let home =
            std::env::temp_dir().join(format!("tf2monitor-log-watcher-{}", std::process::id()));
        fs::create_dir(&home).unwrap();
        let path = resolve_log_path("~/console.log", Some(&home));
        assert_eq!(path, home.join("console.log"));
        assert_eq!(
            resolve_log_path("console.log", Some(&home)),
            Path::new("console.log")
        );
        let bus = Arc::new(Mutex::new(AppBus::default()));
        let mut watcher = LogfileWatcher {
            path: path.clone(),
            status: None,
            last_pos: 0,
            bus: Arc::clone(&bus),
        };
        let parser = LogLineParser::default();

        let mut poll = || {
            watcher.process_new_data(&parser);
            let status = bus.lock().unwrap().logfile_status.clone();
            status.map(|(_, status)| status)
        };
        assert!(poll() == Some(LogFileStatus::Missing));
        fs::create_dir(&path).unwrap();
        assert!(poll() == Some(LogFileStatus::Unreadable));
        fs::remove_dir(&path).unwrap();
        fs::write(&path, "A complete log line\n").unwrap();
        assert!(poll() == Some(LogFileStatus::Reading));
        assert_eq!(watcher.last_pos, fs::metadata(&path).unwrap().len());
        fs::remove_dir_all(&home).unwrap();
    }
}
