use std::{
    env,
    fs::{File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

use chrono::{Local, NaiveDate};
use thiserror::Error;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::EnvFilter;

const LOG_DIRECTORY: &str = "log";
const MAX_FILE_SIZE: u64 = 100 * 1024 * 1024;
const LOG_BASENAME: &str = "assemboratory";

#[derive(Debug, Error)]
pub enum LogInitError {
    #[error("failed to configure log output: {0}")]
    Io(#[from] io::Error),
    #[error("invalid RUST_LOG configuration: {0}")]
    InvalidFilter(#[from] tracing_subscriber::filter::FromEnvError),
    #[error("failed to install the global tracing subscriber: {0}")]
    SetGlobalDefault(#[from] tracing::subscriber::SetGlobalDefaultError),
}

/// Initializes file logging. Keep the returned guard alive until the process exits so that the
/// non-blocking writer is flushed.
pub fn init() -> Result<WorkerGuard, LogInitError> {
    let filter = match env::var("RUST_LOG") {
        Err(env::VarError::NotPresent) => EnvFilter::new("info"),
        _ => EnvFilter::try_from_default_env()?,
    };

    init_with_filter(Path::new(LOG_DIRECTORY), MAX_FILE_SIZE, filter)
}

fn init_with_filter(
    directory: &Path,
    max_file_size: u64,
    filter: EnvFilter,
) -> Result<WorkerGuard, LogInitError> {
    let writer = DailySizeRollingWriter::new(directory, max_file_size)?;
    // Apply backpressure instead of silently dropping records when the queue is full.
    let (non_blocking, guard) = tracing_appender::non_blocking::NonBlockingBuilder::default()
        .lossy(false)
        .finish(writer);
    let subscriber = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(non_blocking)
        .with_ansi(false)
        .finish();
    tracing::subscriber::set_global_default(subscriber)?;
    Ok(guard)
}

/// A record-boundary writer used by tracing's non-blocking appender.
///
/// Unlike post-write size rotation, this checks the complete formatted record before writing it.
/// A record larger than the file limit is rejected because it cannot be both kept intact and
/// stored in a file smaller than that limit.
#[derive(Debug)]
struct DailySizeRollingWriter {
    directory: PathBuf,
    max_file_size: u64,
    current: Option<CurrentFile>,
}

#[derive(Debug)]
struct CurrentFile {
    file: File,
    date: NaiveDate,
    sequence: u32,
    size: u64,
}

impl DailySizeRollingWriter {
    fn new(directory: &Path, max_file_size: u64) -> io::Result<Self> {
        if max_file_size == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "log file size limit must be greater than zero",
            ));
        }

        let directory = if directory.is_absolute() {
            directory.to_path_buf()
        } else {
            env::current_dir()?.join(directory)
        };
        std::fs::create_dir_all(&directory)?;
        Ok(Self {
            directory,
            max_file_size,
            current: None,
        })
    }

    fn open_file(&mut self, date: NaiveDate) -> io::Result<()> {
        let mut sequence = match &self.current {
            Some(current) if current.date == date => {
                current.sequence.checked_add(1).ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "daily log file sequence is exhausted",
                    )
                })?
            }
            _ => 0,
        };

        loop {
            let path = self.directory.join(format!(
                "{LOG_BASENAME}-{}.{sequence:04}.log",
                date.format("%Y-%m-%d")
            ));
            match OpenOptions::new().write(true).create_new(true).open(path) {
                Ok(file) => {
                    self.current = Some(CurrentFile {
                        file,
                        date,
                        sequence,
                        size: 0,
                    });
                    return Ok(());
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    sequence = sequence.checked_add(1).ok_or(error)?;
                }
                Err(error) => return Err(error),
            }
        }
    }

    fn write_at(&mut self, buf: &[u8], date: NaiveDate) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }

        let record_size = u64::try_from(buf.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "log record is too large"))?;
        if record_size > self.max_file_size {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "a complete log record of {record_size} bytes exceeds the {} byte file limit",
                    self.max_file_size
                ),
            ));
        }

        let date_changed = self
            .current
            .as_ref()
            .is_none_or(|current| current.date != date);
        let size_limit_reached = self.current.as_ref().is_some_and(|current| {
            current.size > 0
                && current
                    .size
                    .checked_add(record_size)
                    .is_none_or(|new_size| new_size > self.max_file_size)
        });

        if date_changed || size_limit_reached {
            self.open_file(date)?;
        }

        let write_result = self
            .current
            .as_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "current log file is not open"))?
            .file
            .write_all(buf);

        match write_result {
            Ok(()) => {
                self.current.as_mut().expect("file opened above").size += record_size;
                Ok(buf.len())
            }
            Err(error) => {
                // A partial write may already have changed the file. Never append another record
                // to it with stale size accounting; the next record will use a fresh file.
                self.current = None;
                Err(error)
            }
        }
    }
}

impl Write for DailySizeRollingWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_at(buf, Local::now().date_naive())
    }

    fn flush(&mut self) -> io::Result<()> {
        match &mut self.current {
            Some(current) => current.file.flush(),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    fn log_files(directory: &Path) -> Vec<PathBuf> {
        let mut paths: Vec<_> = std::fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "log"))
            .collect();
        paths.sort();
        paths
    }

    // A record that would cross the size boundary goes entirely into a new file, while a record
    // that fills the current file exactly does not cause an unnecessary rotation.
    #[test]
    fn splits_before_the_limit_without_dividing_records() {
        let temp = tempfile::tempdir().unwrap();
        let today = date(2026, 11, 11);
        let mut writer = DailySizeRollingWriter::new(temp.path(), 12).unwrap();

        writer.write_at(b"first\n", today).unwrap();
        writer.write_at(b"second", today).unwrap();
        writer.write_at(b"third\n", today).unwrap();
        writer.flush().unwrap();

        let files = log_files(temp.path());
        assert_eq!(files.len(), 2);
        assert_eq!(std::fs::read(&files[0]).unwrap(), b"first\nsecond");
        assert_eq!(std::fs::read(&files[1]).unwrap(), b"third\n");
        assert!(
            files
                .iter()
                .all(|path| path.metadata().unwrap().len() <= 12)
        );
    }

    // Crossing midnight rotates even when the current file has ample space left, and numbering
    // restarts for the new date.
    #[test]
    fn rotates_when_the_date_changes() {
        let temp = tempfile::tempdir().unwrap();
        let mut writer = DailySizeRollingWriter::new(temp.path(), 100).unwrap();

        writer.write_at(b"first\n", date(2026, 11, 11)).unwrap();
        writer.write_at(b"second\n", date(2026, 11, 12)).unwrap();

        let files = log_files(temp.path());
        assert_eq!(files.len(), 2);
        assert!(files[0].ends_with("assemboratory-2026-11-11.0000.log"));
        assert!(files[1].ends_with("assemboratory-2026-11-12.0000.log"));
        assert_eq!(std::fs::read(&files[0]).unwrap(), b"first\n");
        assert_eq!(std::fs::read(&files[1]).unwrap(), b"second\n");
    }

    // Keeping an oversized record intact while respecting the file limit is impossible, so the
    // writer rejects it without modifying existing data and remains usable for later records.
    #[test]
    fn rejects_oversized_record_without_corrupting_logs() {
        let temp = tempfile::tempdir().unwrap();
        let today = date(2026, 11, 11);
        let mut writer = DailySizeRollingWriter::new(temp.path(), 5).unwrap();

        writer.write_at(b"ok\n", today).unwrap();
        let error = writer.write_at(b"123456", today).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        writer.write_at(b"yes\n", today).unwrap();

        let files = log_files(temp.path());
        assert_eq!(files.len(), 2);
        assert_eq!(std::fs::read(&files[0]).unwrap(), b"ok\n");
        assert_eq!(std::fs::read(&files[1]).unwrap(), b"yes\n");
    }

    // Initialization creates only the directory; no empty, real-date file should appear before the
    // first record (which may carry an injected date in tests).
    #[test]
    fn opens_the_first_file_only_when_a_record_arrives() {
        let temp = tempfile::tempdir().unwrap();
        let _writer = DailySizeRollingWriter::new(temp.path(), 100).unwrap();
        assert!(log_files(temp.path()).is_empty());
    }

    // Existing files from an earlier process are never truncated; initialization selects the next
    // unused sequence number instead.
    #[test]
    fn does_not_overwrite_an_existing_log_file() {
        let temp = tempfile::tempdir().unwrap();
        let today = Local::now().date_naive();
        let existing = temp.path().join(format!(
            "{LOG_BASENAME}-{}.0000.log",
            today.format("%Y-%m-%d")
        ));
        std::fs::write(&existing, b"existing\n").unwrap();

        let mut writer = DailySizeRollingWriter::new(temp.path(), 100).unwrap();
        writer.write_at(b"new\n", today).unwrap();

        assert_eq!(std::fs::read(existing).unwrap(), b"existing\n");
        let files = log_files(temp.path());
        assert_eq!(files.len(), 2);
        assert_eq!(std::fs::read(&files[1]).unwrap(), b"new\n");
    }

    // A regular file cannot serve as the log directory, and this I/O failure must reach the caller.
    #[test]
    fn fails_when_log_directory_is_not_a_directory() {
        let temp = tempfile::tempdir().unwrap();
        let file_path = temp.path().join("not-a-directory");
        std::fs::write(&file_path, b"file").unwrap();

        let error = DailySizeRollingWriter::new(&file_path, 100).unwrap_err();
        assert!(matches!(
            error.kind(),
            io::ErrorKind::AlreadyExists | io::ErrorKind::NotADirectory
        ));
    }

    // A zero-byte limit cannot store any non-empty record and is rejected as invalid configuration.
    #[test]
    fn rejects_zero_file_size_limit() {
        let temp = tempfile::tempdir().unwrap();
        let error = DailySizeRollingWriter::new(temp.path(), 0).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    // The complete non-blocking tracing path keeps every formatted event intact across a real size
    // rotation and flushes all files when the guard is dropped. An oversized event is rejected by
    // the real worker without preventing later events from being written.
    #[test]
    fn tracing_events_rotate_and_flush_without_dividing_records() {
        let temp = tempfile::tempdir().unwrap();
        let guard = init_with_filter(temp.path(), 256, EnvFilter::new("info")).unwrap();
        let markers: Vec<_> = (1..=8)
            .map(|index| format!("logging-initialization-{index}"))
            .collect();
        tracing::info!(test_event = %markers[0]);
        let oversized_payload = "x".repeat(512);
        tracing::info!(test_event = "oversized", payload = %oversized_payload);
        for marker in &markers[1..] {
            tracing::info!(test_event = %marker);
        }
        drop(guard);

        let files = log_files(temp.path());
        assert!(files.len() >= 2);
        let mut all_content = String::new();
        for path in &files {
            assert!(path.metadata().unwrap().len() <= 256);
            let content = std::fs::read_to_string(path).unwrap();
            assert!(!content.is_empty());
            assert!(content.ends_with('\n'));
            for line in content.lines() {
                // Each physical line must be an entire formatted event, not a fragment whose marker
                // merely becomes whole again when separate files are concatenated.
                assert!(line.contains(" INFO assemboratory::logging::tests: "));
                assert!(line.contains("test_event=logging-initialization-"));
            }
            all_content.push_str(&content);
        }
        for marker in &markers {
            assert_eq!(all_content.matches(marker).count(), 1);
        }
        assert!(!all_content.contains("oversized"));
    }
}
