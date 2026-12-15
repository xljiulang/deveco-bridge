//! Redacted operational logs.

use chrono::Local;
use serde::Serialize;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LogEntry {
    pub time: String,
    pub level: String,
    pub message: String,
}

pub struct Logger {
    capacity: usize,
    entries: Mutex<VecDeque<LogEntry>>,
    file: Option<PathBuf>,
}

impl Logger {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            entries: Mutex::new(VecDeque::new()),
            file: None,
        }
    }

    pub fn with_file(capacity: usize, directory: impl AsRef<Path>) -> Self {
        let directory = directory.as_ref();
        let _ = std::fs::create_dir_all(directory);
        Self {
            capacity,
            entries: Mutex::new(VecDeque::new()),
            file: Some(directory.join("deveco-bridge.log")),
        }
    }

    pub fn log(&self, level: &str, message: impl Into<String>) {
        let message = redact_secrets(&message.into());
        let entry = LogEntry {
            time: Local::now().to_rfc3339(),
            level: level.to_string(),
            message: message.clone(),
        };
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
        if let Some(path) = &self.file {
            let line = format!("{} [{}] {}\n", Local::now().to_rfc3339(), level, message);
            use std::io::Write;
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
            {
                let _ = file.write_all(line.as_bytes());
            }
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
}
