//! Logging. Everything goes to the console (visible in dev). Warnings and errors are also written
//! to `<data dir>/logs/thamrai.log`, which is rotated at 1 MB with two old files kept.
//! Routine lines (every session and event) are deliberately not written to disk, so the log
//! never becomes a second copy of your usage history.

use log::{Level, LevelFilter, Log, Metadata, Record};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const MAX_BYTES: u64 = 1024 * 1024;
pub const OLD_FILES: usize = 2;
const FILE_NAME: &str = "thamrai.log";

/// An append-only log file that rotates itself.
pub struct RotatingFile {
    dir: PathBuf,
    file: Option<File>,
    size: u64,
    max_bytes: u64,
}

impl RotatingFile {
    pub fn open(dir: &Path, max_bytes: u64) -> std::io::Result<RotatingFile> {
        fs::create_dir_all(dir)?;
        let mut me = RotatingFile { dir: dir.to_path_buf(), file: None, size: 0, max_bytes };
        me.reopen()?;
        Ok(me)
    }

    fn path(&self, n: usize) -> PathBuf {
        if n == 0 {
            self.dir.join(FILE_NAME)
        } else {
            self.dir.join(format!("{FILE_NAME}.{n}"))
        }
    }

    fn reopen(&mut self) -> std::io::Result<()> {
        let f = OpenOptions::new().create(true).append(true).open(self.path(0))?;
        self.size = f.metadata().map(|m| m.len()).unwrap_or(0);
        self.file = Some(f);
        Ok(())
    }

    /// thamrai.log.1 -> .2, thamrai.log -> .1; the oldest is dropped.
    fn rotate(&mut self) -> std::io::Result<()> {
        self.file = None;
        let _ = fs::remove_file(self.path(OLD_FILES));
        for n in (1..OLD_FILES).rev() {
            if self.path(n).exists() {
                fs::rename(self.path(n), self.path(n + 1))?;
            }
        }
        fs::rename(self.path(0), self.path(1))?;
        self.reopen()
    }

    pub fn write_line(&mut self, line: &str) -> std::io::Result<()> {
        let need = line.len() as u64 + 1;
        if self.size > 0 && self.size + need > self.max_bytes {
            self.rotate()?;
        }
        if let Some(f) = self.file.as_mut() {
            writeln!(f, "{line}")?;
            self.size += need;
        }
        Ok(())
    }
}

struct AppLogger {
    sink: Mutex<Option<RotatingFile>>,
}

static LOGGER: AppLogger = AppLogger { sink: Mutex::new(None) };

impl Log for AppLogger {
    fn enabled(&self, _: &Metadata) -> bool {
        true
    }

    fn log(&self, record: &Record) {
        let level = match record.level() {
            Level::Error => "ERROR",
            Level::Warn => "WARN ",
            Level::Info => "INFO ",
            Level::Debug => "DEBUG",
            Level::Trace => "TRACE",
        };
        let line = format!("[{}] {}  {}", crate::timeutil::fmt_ts(crate::timeutil::now_ts()), level, record.args());
        eprintln!("{line}");
        if record.level() <= Level::Warn {
            if let Ok(mut guard) = self.sink.lock() {
                if let Some(file) = guard.as_mut() {
                    let _ = file.write_line(&line);
                }
            }
        }
    }

    fn flush(&self) {}
}

pub fn init() {
    let level = match std::env::var("THAMRAI_LOG").as_deref() {
        Ok("debug") => LevelFilter::Debug,
        _ => LevelFilter::Info,
    };
    if log::set_logger(&LOGGER).is_ok() {
        log::set_max_level(level);
    }
    // A panic anywhere should leave a trace in the log file too.
    std::panic::set_hook(Box::new(|info| log::error!("panic: {info}")));
}

/// Starts writing warnings and errors to `<data dir>/logs/`.
pub fn enable_file(data_dir: &Path) {
    match RotatingFile::open(&data_dir.join("logs"), MAX_BYTES) {
        Ok(f) => {
            if let Ok(mut guard) = LOGGER.sink.lock() {
                *guard = Some(f);
            }
        }
        Err(e) => log::error!("could not open the log file: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("thamrai-log-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn rotates_at_the_limit_and_keeps_two_old_files() {
        let dir = temp("rot");
        let mut f = RotatingFile::open(&dir, 100).unwrap();
        for i in 0..40 {
            f.write_line(&format!("line number {i:03} with some padding text")).unwrap();
        }
        let names: Vec<String> = {
            let mut v: Vec<String> =
                fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
            v.sort();
            v
        };
        assert_eq!(names, ["thamrai.log", "thamrai.log.1", "thamrai.log.2"]);
        for n in &names {
            assert!(fs::metadata(dir.join(n)).unwrap().len() <= 100, "{n} exceeds the limit");
        }
        // the newest line is in the current file, older ones moved to .1 and .2
        assert!(fs::read_to_string(dir.join("thamrai.log")).unwrap().contains("039"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn appends_to_an_existing_file() {
        let dir = temp("app");
        {
            let mut f = RotatingFile::open(&dir, MAX_BYTES).unwrap();
            f.write_line("first").unwrap();
        }
        let mut f = RotatingFile::open(&dir, MAX_BYTES).unwrap();
        f.write_line("second").unwrap();
        assert_eq!(fs::read_to_string(dir.join("thamrai.log")).unwrap(), "first\nsecond\n");
        let _ = fs::remove_dir_all(&dir);
    }
}
