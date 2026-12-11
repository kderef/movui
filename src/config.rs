//! Settings stored in a small `key = value` file.

use std::fs;
use std::io;
use std::path::PathBuf;

/// Choices for "repeat after completion", in minutes (0 = off).
pub const REPEAT_CHOICES: [u64; 6] = [0, 1, 5, 15, 30, 60];

#[derive(Default)]
pub struct Config {
    pub source: Option<PathBuf>,
    pub destination: Option<PathBuf>,
    pub repeat_minutes: u64,
}

/// `$XDG_CONFIG_HOME/movui/config`, or `~/.config/movui/config`.
pub fn path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
        });
    base.join("movui").join("config")
}

impl Config {
    /// Loads the config file. A missing file gives the defaults.
    pub fn load() -> Result<Config, String> {
        let text = match fs::read_to_string(path()) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Config::default()),
            Err(e) => return Err(e.to_string()),
        };
        let mut config = Config::default();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return Err(format!("line {}: expected `key = value`", n + 1));
            };
            let value = value.trim();
            match key.trim() {
                "source" => config.source = (!value.is_empty()).then(|| value.into()),
                "destination" => config.destination = (!value.is_empty()).then(|| value.into()),
                "repeat_minutes" => {
                    config.repeat_minutes = value
                        .parse()
                        .map_err(|_| format!("line {}: repeat_minutes must be a number", n + 1))?
                }
                other => return Err(format!("line {}: unknown key `{other}`", n + 1)),
            }
        }
        Ok(config)
    }

    pub fn save(&self) -> io::Result<()> {
        let show = |p: &Option<PathBuf>| {
            p.as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        };
        let text = format!(
            "# MovUI configuration\n\
             source = {}\n\
             destination = {}\n\
             # minutes to wait after a run before moving again (0 = off)\n\
             repeat_minutes = {}\n",
            show(&self.source),
            show(&self.destination),
            self.repeat_minutes
        );
        let path = path();
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(path, text)
    }
}
