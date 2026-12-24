use deveco_bridge::http_trace::{HttpTraceRecord, HttpTraceStore};
use deveco_bridge::settings::HttpLogFilter;
use std::collections::BTreeMap;

fn record(status: u16, result: &str) -> HttpTraceRecord {
    HttpTraceRecord {
        id: "trace-1".to_string(),
        started_at: "2026-12-15T00:00:00+08:00".to_string(),
        method: "POST".to_string(),
        path: "/v1/chat/completions".to_string(),
        protocol: "chat".to_string(),
        stream: true,
        elapsed_ms: 123,
        status,
        result: result.to_string(),
        request_headers: BTreeMap::from([
            (
                "Authorization".to_string(),
                "Bearer disk-secret".to_string(),
            ),
            ("Cookie".to_string(), "sid=cookie-secret".to_string()),
            ("x-api-key".to_string(), "api-secret".to_string()),
            ("content-type".to_string(), "application/json".to_string()),
        ]),
        request_body: b"{\"prompt\":\"Authorization: Bearer body-secret\"}".to_vec(),
        request_truncated: false,
        response_headers: BTreeMap::from([(
            "content-type".to_string(),
            "text/event-stream".to_string(),
        )]),
        response_body: b"data: {\"content\":\"OK\"}\n\ndata: [DONE]\n".to_vec(),
        response_truncated: false,
    }
}

#[test]
fn all_policy_writes_redacted_request_response_and_summary() {
    let temp = tempfile::tempdir().unwrap();
    let store = HttpTraceStore::new(temp.path());

    let summary = store
        .record(&record(200, "completed"), HttpLogFilter::All)
        .unwrap()
        .unwrap();

    assert_eq!(summary.id, "trace-1");
    assert_eq!(summary.status, 200);
    let listing = store.list(10).unwrap();
    assert_eq!(listing.len(), 1);
    let paths = store.record_paths("trace-1").unwrap();
    assert!(paths.request.exists());
    assert!(paths.response.exists());
    let all_text = format!(
        "{}{}",
        std::fs::read_to_string(paths.request).unwrap(),
        std::fs::read_to_string(paths.response).unwrap()
    );
    for secret in ["disk-secret", "cookie-secret", "api-secret", "body-secret"] {
        assert!(!all_text.contains(secret));
    }
    assert!(all_text.contains("[REDACTED]"));
}

#[test]
fn abnormal_policy_drops_success_but_keeps_failures() {
    let temp = tempfile::tempdir().unwrap();
    let store = HttpTraceStore::new(temp.path());

    assert!(store
        .record(&record(200, "completed"), HttpLogFilter::Abnormal)
        .unwrap()
        .is_none());
    let failed = store
        .record(&record(500, "failed"), HttpLogFilter::Abnormal)
        .unwrap()
        .unwrap();

    assert_eq!(failed.result, "failed");
    assert_eq!(store.list(10).unwrap().len(), 1);
}

#[test]
fn summary_preserves_truncation_flags() {
    let temp = tempfile::tempdir().unwrap();
    let store = HttpTraceStore::new(temp.path());
    let mut truncated = record(500, "failed");
    truncated.request_truncated = true;
    truncated.response_truncated = true;

    let summary = store
        .record(&truncated, HttpLogFilter::Abnormal)
        .unwrap()
        .unwrap();

    assert!(summary.request_truncated);
    assert!(summary.response_truncated);
}

#[test]
fn list_removes_expired_trace_files() {
    let temp = tempfile::tempdir().unwrap();
    let store = HttpTraceStore::new(temp.path());
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(8 * 24 * 60 * 60);
    let path = temp.path().join("old.request.http");
    std::fs::write(&path, b"old").unwrap();
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_modified(old).unwrap();

    let list = store.list(10).unwrap();

    assert!(list.is_empty());
    assert!(!path.exists());
}

#[test]
fn meta_path_returns_validated_meta_file_path() {
    let temp = tempfile::tempdir().unwrap();
    let store = HttpTraceStore::new(temp.path());

    assert_eq!(
        store.meta_path("trace-1").unwrap(),
        temp.path().join("trace-1.meta.json")
    );
    assert!(store.meta_path("../escape").is_err());
}
