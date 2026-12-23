//! Redacted operational logs.

use chrono::Local;
use serde::Serialize;
use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const DEFAULT_LOG_LIMIT_BYTES: u64 = 10 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LogEntry {
    pub time: String,
    pub level: String,
    pub message: String,
}

pub struct Logger {
    capacity: usize,
    entries: Mutex<VecDeque<LogEntry>>,
    file: Mutex<Option<File>>,
    path: Option<PathBuf>,
    max_file_bytes: u64,
}

impl Logger {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: Mutex::new(VecDeque::new()),
            file: Mutex::new(None),
            path: None,
            max_file_bytes: DEFAULT_LOG_LIMIT_BYTES,
        }
    }

    pub fn with_file(capacity: usize, directory: impl AsRef<Path>) -> Self {
        let mut logger = Self::new(capacity);
        let path = directory.as_ref().join("deveco-bridge.log");
        logger.path = Some(path.clone());
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(content) = std::fs::read_to_string(&path) {
            let entries = logger
                .entries
                .get_mut()
                .unwrap_or_else(|error| error.into_inner());
            for line in content.lines().rev() {
                let Some(entry) = parse_entry(line) else {
                    continue;
                };
                entries.push_front(entry);
                if entries.len() >= logger.capacity {
                    break;
                }
            }
        }
        *logger
            .file
            .get_mut()
            .unwrap_or_else(|error| error.into_inner()) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok();
        logger
    }

    #[cfg(test)]
    fn with_file_limit(capacity: usize, directory: impl AsRef<Path>, max_file_bytes: u64) -> Self {
        let mut logger = Self::with_file(capacity, directory);
        logger.max_file_bytes = max_file_bytes.max(1);
        logger
    }

    pub fn log(&self, level: &str, message: impl Into<String>) {
        let time = Local::now().to_rfc3339();
        let message = redact_secrets(&message.into());
        let entry = LogEntry {
            time: time.clone(),
            level: level.to_string(),
            message: message.clone(),
        };
        self.write_file_entry(&format!("{time} [{level}] {message}"));
        {
            let mut entries = self
                .entries
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            while entries.len() >= self.capacity {
                entries.pop_front();
            }
            entries.push_back(entry);
        }
    }

    pub fn recent(&self, limit: usize) -> Vec<LogEntry> {
        let entries = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let skip = entries.len().saturating_sub(limit);
        entries.iter().skip(skip).cloned().collect()
    }

    fn write_file_entry(&self, line: &str) {
        let Some(path) = self.path.as_ref() else {
            return;
        };
        let Ok(mut file) = self.file.lock() else {
            return;
        };
        let current_size = file
            .as_ref()
            .and_then(|file| file.metadata().ok())
            .map(|metadata| metadata.len())
            .unwrap_or(0);
        if current_size.saturating_add(line.len() as u64 + 1) > self.max_file_bytes {
            *file = None;
            let rotated = path.with_extension("log.1");
            let _ = std::fs::remove_file(&rotated);
            let _ = std::fs::rename(path, &rotated);
            *file = OpenOptions::new().create(true).append(true).open(path).ok();
        }
        if let Some(file) = file.as_mut() {
            let _ = writeln!(file, "{line}");
        }
    }
}

fn parse_entry(line: &str) -> Option<LogEntry> {
    let (time, rest) = line.split_once(' ')?;
    let rest = rest.strip_prefix('[')?;
    let (level, message) = rest.split_once("] ")?;
    if time.is_empty() || level.is_empty() {
        return None;
    }
    Some(LogEntry {
        time: time.to_string(),
        level: level.to_string(),
        message: redact_secrets(message),
    })
}

pub fn redact_secrets(input: &str) -> String {
    let mut result = input.to_string();
    for (prefix, replacement) in [
        ("Bearer ", "[REDACTED]"),
        ("authorization:", "[REDACTED]"),
        ("Authorization:", "[REDACTED]"),
        ("cookie:", "[REDACTED]"),
        ("Cookie:", "[REDACTED]"),
        ("x-api-key:", "[REDACTED]"),
        ("X-Api-Key:", "[REDACTED]"),
    ] {
        result = redact_after(&result, prefix, replacement);
    }
    result
}

fn redact_after(input: &str, marker: &str, replacement: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let marker_lower = marker.to_ascii_lowercase();
    let mut output = String::with_capacity(input.len());
    let mut cursor = 0;
    while let Some(relative) = lower[cursor..].find(&marker_lower) {
        let start = cursor + relative;
        let value_start = start + marker.len();
        let end = input[value_start..]
            .find(['\r', '\n'])
            .map_or(input.len(), |offset| value_start + offset);
        output.push_str(&input[cursor..start]);
        output.push_str(replacement);
        cursor = end;
    }
    output.push_str(&input[cursor..]);
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_authorization_cookie_and_api_key_values() {
        let input = "Authorization: Bearer secret-token\nCookie: sid=one\nx-api-key: local-secret";
        let output = redact_secrets(input);
        assert!(!output.contains("secret-token"));
        assert!(!output.contains("sid=one"));
        assert!(!output.contains("local-secret"));
        assert_eq!(output.matches("[REDACTED]").count(), 3);
    }

    #[test]
    fn recent_returns_info_entries() {
        let logger = Logger::new(4);

        logger.log("info", "application started");

        let entries = logger.recent(10);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].level, "info");
        assert_eq!(entries[0].message, "application started");
    }

    #[test]
    fn file_sink_records_info_level() {
        let dir = tempfile::tempdir().unwrap();
        let logger = Logger::with_file(4, dir.path());

        logger.log("info", "application started");

        let text = std::fs::read_to_string(dir.path().join("deveco-bridge.log")).unwrap();
        assert!(text.contains("[info] application started"));
    }

    #[test]
    fn file_sink_restores_recent_entries_and_skips_malformed_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deveco-bridge.log");
        std::fs::write(
            &path,
            "broken line\n\
             2026-12-19T19:15:02+08:00 [info] first message\n\
             2026-12-19T19:16:44+08:00 [warn] second message\n\
             2026-12-19T19:17:00+08:00 [error] third message\n",
        )
        .unwrap();

        let logger = Logger::with_file(2, dir.path());
        let entries = logger.recent(10);

        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].level, "warn");
        assert_eq!(entries[0].message, "second message");
        assert_eq!(entries[1].level, "error");
        assert_eq!(entries[1].message, "third message");
    }

    #[test]
    fn file_sink_rotates_when_the_size_limit_is_reached() {
        let dir = tempfile::tempdir().unwrap();
        let logger = Logger::with_file_limit(8, dir.path(), 80);

        logger.log("info", "first message that is reasonably long");
        logger.log("info", "second message that forces rotation");

        assert!(dir.path().join("deveco-bridge.log").is_file());
        assert!(dir.path().join("deveco-bridge.log.1").is_file());
        assert!(
            std::fs::read_to_string(dir.path().join("deveco-bridge.log.1"))
                .unwrap()
                .contains("first message")
        );
    }
}
