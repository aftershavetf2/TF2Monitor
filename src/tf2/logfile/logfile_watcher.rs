use super::line_parser::LogLineParser;
use crate::appbus::AppBus;
use crate::config::{LOGFILE_FILE_NOT_EXIST_DELAY, LOGFILE_LOOP_DELAY};
use crate::models::app_settings::AppSettings;
use crate::utils::BoxResult;
use fs_err as fs;
use std::io::Read;
use std::io::Seek;
use std::io::SeekFrom;
use std::path::Path;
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
        filename: settings.log_filename.clone(),
        last_pos: 0,
        bus: Arc::clone(bus),
    };

    thread::spawn(move || watcher.run(stop))
}

pub struct LogfileWatcher {
    pub filename: String,
    pub last_pos: u64,

    bus: Arc<Mutex<AppBus>>,
}

impl LogfileWatcher {
    fn run(&mut self, stop: mpsc::Receiver<()>) {
        let parser = LogLineParser::default();
        log::info!(
            "Logfile watcher started. Will monitor file: {}",
            self.filename
        );

        self.goto_last_pos();

        let mut delay = LOGFILE_LOOP_DELAY;
        while matches!(
            stop.recv_timeout(delay),
            Err(mpsc::RecvTimeoutError::Timeout)
        ) {
            self.process_new_data(&parser);
            delay = if Path::new(&self.filename).exists() {
                LOGFILE_LOOP_DELAY
            } else {
                LOGFILE_FILE_NOT_EXIST_DELAY
            };
        }
        if Path::new(&self.filename).exists() {
            self.process_new_data(&parser);
        }
    }

    /// Go to the last position in the file
    fn goto_last_pos(&mut self) {
        self.last_pos = 0;

        let file = fs::File::open(self.filename.as_str());
        if let Ok(file) = file
            && let Ok(metadata) = file.metadata()
        {
            log::info!("Moving to the end of TF2 console.log.");

            self.last_pos = metadata.len();
        }
    }

    pub fn process_new_data(&mut self, parser: &LogLineParser) {
        if !Path::new(&self.filename).exists() {
            log::warn!(
                "TF2 console.log file does not exist (yet?), or wrong path? Waiting a bit... Filename: {}",
                self.filename
            );
            return;
        }

        // log::info!("Processing new data");
        let new_data = self.read_new_data();
        if let Ok(new_data) = new_data {
            let lines: Vec<&str> = new_data.lines().collect();
            log::debug!("Got {} new lines in the logfile", lines.len());
            for line in lines {
                let msg = parser.parse_event(line);
                if let Some(msg) = msg {
                    let mut bus = self.bus.lock().unwrap();
                    bus.send_logline(msg);
                }
            }
        } else {
            log::error!("Error reading new data. Moving to last position in file.");
            self.goto_last_pos();
        }
    }

    fn read_new_data(&mut self) -> BoxResult<String> {
        let mut file = fs::File::open(self.filename.as_str())?;

        // Get new file length, if same as old, we're done.
        let file_len = file.metadata()?.len();
        if file_len == self.last_pos {
            return Ok("".to_string());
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
