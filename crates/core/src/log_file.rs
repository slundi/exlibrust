//! Log file of the front-ends: the terminal belongs to the TUI and the GUI
//! has none, so log records go to a file (level from the `EXLIBRUST_LOG`
//! environment variable, `info` by default). The library itself only logs
//! through the `log` facade; a front-end installs this backend with [`init`].

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::Path,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use log::{LevelFilter, Log, Metadata, Record};

use crate::Result;

/// Environment variable selecting the log level (`error` … `trace`, `off`).
pub const LEVEL_VARIABLE: &str = "EXLIBRUST_LOG";

/// `log` implementation appending to a file.
pub struct FileLogger {
    file: Mutex<File>,
    level: LevelFilter,
}

impl FileLogger {
    /// Opens (or creates) `path` for appending, creating its folder; records
    /// above `level` are dropped.
    ///
    /// # Errors
    ///
    /// I/O errors creating the folder or opening the file.
    pub fn open(path: &Path, level: LevelFilter) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        Ok(Self {
            file: Mutex::new(file),
            level,
        })
    }
}

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level() <= self.level
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let Ok(mut file) = self.file.lock() else {
            return;
        };
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        let line = format!(
            "{} {:<5} {}: {}\n",
            utc_timestamp(seconds),
            record.level(),
            record.target(),
            record.args()
        );
        // A logger has nowhere to report its own write failures.
        file.write_all(line.as_bytes()).ok();
    }

    fn flush(&self) {
        if let Ok(mut file) = self.file.lock() {
            // Same as above: flush failures cannot be reported anywhere.
            file.flush().ok();
        }
    }
}

/// Installs a [`FileLogger`] on `path` as the global `log` backend, at the
/// level named by [`LEVEL_VARIABLE`].
///
/// # Errors
///
/// [`Error::Io`](crate::Error::Io) when the file cannot be opened or a
/// logger is already installed.
pub fn init(path: &Path) -> Result<()> {
    let level = level_from(std::env::var(LEVEL_VARIABLE).ok().as_deref());
    let logger = FileLogger::open(path, level)?;
    log::set_boxed_logger(Box::new(logger)).map_err(io::Error::other)?;
    log::set_max_level(level);
    Ok(())
}

/// Parses a level name; unknown or missing means `info`.
fn level_from(value: Option<&str>) -> LevelFilter {
    value
        .and_then(|name| name.trim().parse().ok())
        .unwrap_or(LevelFilter::Info)
}

/// `YYYY-MM-DDTHH:MM:SSZ` for seconds since the Unix epoch.
///
/// # Examples
///
/// ```
/// use exlibrust_core::log_file::utc_timestamp;
///
/// assert_eq!(utc_timestamp(951_782_400), "2000-02-29T00:00:00Z");
/// ```
#[must_use]
pub fn utc_timestamp(seconds: u64) -> String {
    let days = seconds / 86_400;
    let time = seconds % 86_400;
    // Civil-from-days (Howard Hinnant), with unsigned arithmetic for dates
    // after 1970.
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        time / 3_600,
        time % 3_600 / 60,
        time % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_utc_timestamp_known_dates() {
        assert_eq!(utc_timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_timestamp(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(utc_timestamp(1_798_761_599), "2026-12-31T23:59:59Z");
        assert_eq!(utc_timestamp(4_107_542_400), "2100-03-01T00:00:00Z");
    }

    #[test]
    fn test_level_from_environment_value() {
        assert_eq!(level_from(None), LevelFilter::Info);
        assert_eq!(level_from(Some("debug")), LevelFilter::Debug);
        assert_eq!(level_from(Some(" OFF ")), LevelFilter::Off);
        assert_eq!(level_from(Some("loud")), LevelFilter::Info);
    }

    #[test]
    fn test_file_logger_appends_enabled_records() {
        let dir = std::env::temp_dir().join(format!("exlibrust-core-log-{}", std::process::id()));
        let path = dir.join("nested").join("exlibrust.log");
        let logger = FileLogger::open(&path, LevelFilter::Info).unwrap();
        for (level, text) in [(log::Level::Info, "kept"), (log::Level::Debug, "dropped")] {
            logger.log(
                &Record::builder()
                    .level(level)
                    .target("exlibrust")
                    .args(format_args!("{text}"))
                    .build(),
            );
        }
        logger.flush();
        let content = fs::read_to_string(&path).unwrap();
        assert!(content.ends_with("Z INFO  exlibrust: kept\n"), "{content}");
        assert!(!content.contains("dropped"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
