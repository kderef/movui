//! Minimal logger: writes to a log file and keeps lines in memory for the Logs panel.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use log::{Level, LevelFilter, Log, Metadata, Record};

struct Logger {
    file: Mutex<Option<File>>,
    lines: Mutex<Vec<String>>,
}

static LOGGER: OnceLock<Logger> = OnceLock::new();

/// Where the log file lives: `$XDG_STATE_HOME/movui/movui.log` (or `~/.local/state/...`).
pub fn log_path() -> PathBuf {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state")
        });
    state.join("movui").join("movui.log")
}

pub fn init() {
    let path = log_path();
    let file = path
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|_| OpenOptions::new().create(true).append(true).open(&path));
    let file = match file {
        Ok(f) => Some(f),
        Err(e) => {
            eprintln!("could not open log file {}: {e}", path.display());
            None
        }
    };
    let logger = LOGGER.get_or_init(|| Logger {
        file: Mutex::new(file),
        lines: Mutex::new(Vec::new()),
    });
    log::set_logger(logger).expect("logger already set");
    log::set_max_level(LevelFilter::Info);
}

/// The log lines written since startup.
pub fn lines() -> Vec<String> {
    LOGGER
        .get()
        .map(|l| l.lines.lock().unwrap().clone())
        .unwrap_or_default()
}

impl Log for Logger {
    fn enabled(&self, m: &Metadata) -> bool {
        // Our own info logs, but only warnings and errors from libraries (gpui is chatty).
        m.level()
            <= if m.target().starts_with("movui") {
                Level::Info
            } else {
                Level::Warn
            }
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let time = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        let line = format!("{time} {:<5} {}", record.level(), record.args());
        eprintln!("{line}");
        if let Some(file) = self.file.lock().unwrap().as_mut() {
            let _ = writeln!(file, "{line}");
        }
        self.lines.lock().unwrap().push(line);
    }

    fn flush(&self) {}
}
