//! Redacted, bounded HTTP request/response traces.

use crate::logging::redact_secrets;
use crate::settings::HttpLogFilter;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

const MAX_TOTAL_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Debug, Clone)]
pub struct HttpTraceRecord {
    pub id: String,
    pub started_at: String,
    pub method: String,
    pub path: String,
    pub protocol: String,
    pub stream: bool,
    pub elapsed_ms: u64,
    pub status: u16,
    pub result: String,
    pub request_headers: BTreeMap<String, String>,
    pub request_body: Vec<u8>,
    pub request_truncated: bool,
    pub response_headers: BTreeMap<String, String>,
    pub response_body: Vec<u8>,
    pub response_truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpTraceSummary {
    pub id: String,
    pub started_at: String,
    pub method: String,
    pub path: String,
    pub status: u16,
    pub elapsed_ms: u64,
    pub protocol: String,
    pub stream: bool,
    pub request_bytes: u64,
    pub response_bytes: u64,
    pub request_truncated: bool,
    pub response_truncated: bool,
    pub result: String,
}

#[derive(Debug, Clone)]
pub struct HttpTracePaths {
    pub request: PathBuf,
    pub response: PathBuf,
}

#[derive(Debug, Clone)]
pub struct HttpTraceStore {
    root: PathBuf,
    last_cleanup_ms: Arc<AtomicU64>,
}

impl HttpTraceStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            last_cleanup_ms: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn record(
        &self,
        record: &HttpTraceRecord,
        policy: HttpLogFilter,
    ) -> Result<Option<HttpTraceSummary>, String> {
        let _ = self.cleanup_if_due();
        if policy == HttpLogFilter::Abnormal
            && record.status >= 200
            && record.status < 400
            && record.result == "completed"
        {
            return Ok(None);
        }
        let id = validate_id(&record.id)?;
        std::fs::create_dir_all(&self.root).map_err(|error| error.to_string())?;
        let request = sanitize_headers(&record.request_headers);
        let response = sanitize_headers(&record.response_headers);
        let request_body = String::from_utf8_lossy(&record.request_body);
        let response_body = String::from_utf8_lossy(&record.response_body);
        let request_text = format!(
            "{} {} HTTP/1.1\r\n{}\r\n{}\r\n{}",
            record.method,
            record.path,
            format_headers(&request),
            format_headers(&request_headers_content_length(&record.request_body)),
            redact_secrets(&request_body)
        );
        let response_text = format!(
            "HTTP/1.1 {}\r\n{}\r\n{}\r\n{}",
            record.status,
            format_headers(&response),
            format_headers(&request_headers_content_length(&record.response_body)),
            redact_secrets(&response_body)
        );
        let paths = self.paths(id)?;
        std::fs::write(&paths.request, request_text).map_err(|error| error.to_string())?;
        std::fs::write(&paths.response, response_text).map_err(|error| error.to_string())?;
        let summary = HttpTraceSummary {
            id: record.id.clone(),
            started_at: record.started_at.clone(),
            method: record.method.clone(),
            path: record.path.clone(),
            status: record.status,
            elapsed_ms: record.elapsed_ms,
            protocol: record.protocol.clone(),
            stream: record.stream,
            request_bytes: record.request_body.len() as u64,
            response_bytes: record.response_body.len() as u64,
            request_truncated: record.request_truncated,
            response_truncated: record.response_truncated,
            result: record.result.clone(),
        };
        let meta = serde_json::to_vec_pretty(&summary).map_err(|error| error.to_string())?;
        std::fs::write(self.meta_path(id)?, meta).map_err(|error| error.to_string())?;
        Ok(Some(summary))
    }

    pub fn list(&self, limit: usize) -> Result<Vec<HttpTraceSummary>, String> {
        let _ = self.cleanup_if_due();
        if !self.root.exists() {
            return Ok(Vec::new());
        }
        let mut summaries = Vec::new();
        for entry in std::fs::read_dir(&self.root).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            if !entry.file_name().to_string_lossy().ends_with(".meta.json") {
                continue;
            }
            let bytes = std::fs::read(entry.path()).map_err(|error| error.to_string())?;
            if let Ok(summary) = serde_json::from_slice(&bytes) {
                summaries.push(summary);
            }
        }
        summaries.sort_by(|left: &HttpTraceSummary, right| right.started_at.cmp(&left.started_at));
        summaries.truncate(limit);
        Ok(summaries)
    }

    pub fn record_paths(&self, id: &str) -> Result<HttpTracePaths, String> {
        self.paths(validate_id(id)?)
    }

    pub fn cleanup(&self) -> Result<(), String> {
        if !self.root.exists() {
            return Ok(());
        }
        let now = SystemTime::now();
        let mut files = Vec::new();
        let mut total = 0u64;
        for entry in std::fs::read_dir(&self.root).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            let metadata = entry.metadata().map_err(|error| error.to_string())?;
            if !metadata.is_file() {
                continue;
            }
            let modified = metadata.modified().unwrap_or(now);
            if now.duration_since(modified).unwrap_or_default() > MAX_AGE {
                let _ = std::fs::remove_file(entry.path());
                continue;
            }
            total = total.saturating_add(metadata.len());
            files.push((modified, entry.path(), metadata.len()));
        }
        files.sort_by_key(|(modified, _, _)| *modified);
        for (_, path, length) in files {
            if total <= MAX_TOTAL_BYTES {
                break;
            }
            if std::fs::remove_file(path).is_ok() {
                total = total.saturating_sub(length);
            }
        }
        Ok(())
    }

    fn cleanup_if_due(&self) -> Result<(), String> {
        let now = chrono::Utc::now().timestamp_millis().max(0) as u64;
        let last = self.last_cleanup_ms.load(Ordering::Relaxed);
        if last != 0 && now.saturating_sub(last) < 60_000 {
            return Ok(());
        }
        self.last_cleanup_ms.store(now, Ordering::Relaxed);
        self.cleanup()
    }

    fn paths(&self, id: &str) -> Result<HttpTracePaths, String> {
        Ok(HttpTracePaths {
            request: self.root.join(format!("{id}.request.http")),
            response: self.root.join(format!("{id}.response.http")),
        })
    }

    pub fn meta_path(&self, id: &str) -> Result<PathBuf, String> {
        let id = validate_id(id)?;
        Ok(self.root.join(format!("{id}.meta.json")))
    }
}

fn validate_id(id: &str) -> Result<&str, String> {
    if id.is_empty()
        || id.len() > 128
        || id
            .bytes()
            .any(|byte| !(byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'))
    {
        return Err("无效的 HTTP Trace ID".to_string());
    }
    Ok(id)
}

fn sanitize_headers(headers: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    headers
        .iter()
        .map(|(name, value)| {
            let lower = name.to_ascii_lowercase();
            let sensitive = lower.contains("authorization")
                || lower.contains("cookie")
                || lower.contains("api-key")
                || lower.contains("token");
            let value = if sensitive {
                "[REDACTED]".to_string()
            } else {
                redact_secrets(value)
            };
            (name.clone(), value)
        })
        .collect()
}

fn request_headers_content_length(body: &[u8]) -> BTreeMap<String, String> {
    BTreeMap::from([("content-length".to_string(), body.len().to_string())])
}

fn format_headers(headers: &BTreeMap<String, String>) -> String {
    headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .collect()
}
