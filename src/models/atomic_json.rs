use serde::Serialize;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

pub(super) fn write_json_atomically(
    path: &Path,
    document: &impl Serialize,
    replace: bool,
) -> io::Result<()> {
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let (temporary, file) = create_temp_file(directory)?;
    let result = write_staged_json(file, document).and_then(|()| {
        if replace {
            fs::rename(&temporary, path)?;
        } else {
            // Publish atomically without overwriting a file at the selected path.
            fs::hard_link(&temporary, path)?;
        }
        Ok(())
    });
    if let Err(error) = fs::remove_file(&temporary)
        && error.kind() != io::ErrorKind::NotFound
    {
        log::warn!("Could not remove {}: {error}", temporary.display());
    }
    #[cfg(unix)]
    if result.is_ok()
        && let Err(error) = File::open(directory).and_then(|directory| directory.sync_all())
    {
        log::warn!("Could not sync {}: {error}", directory.display());
    }
    result
}

fn create_temp_file(directory: &Path) -> io::Result<(PathBuf, File)> {
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    loop {
        let name = format!(
            ".tf2monitor-json-{}-{}.tmp",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        );
        let temporary = directory.join(name);
        match options.open(&temporary) {
            Ok(file) => return Ok((temporary, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
}

fn write_staged_json(mut file: File, document: &impl Serialize) -> io::Result<()> {
    serde_json::to_writer_pretty(&mut file, document)?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    Ok(())
}
