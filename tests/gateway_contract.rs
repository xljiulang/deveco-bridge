use deveco_bridge::account::{AccountService, AccountState, AccountStore, LoginResult};
use deveco_bridge::deveco_api::{DevEcoClient, ModelCatalog};
use deveco_bridge::gateway::{GatewayConfig, GatewayHandle, RateLimitPolicy};
use deveco_bridge::http_trace::HttpTraceStore;
use deveco_bridge::logging::Logger;
use deveco_bridge::settings::HttpLogFilter;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use wiremock::matchers::{body_partial_json, header, header_exists, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn sse_text() -> String {
    [
        r#"data: {"id":"chatcmpl-1","object":"chat.completion.chunk","created":1,"model":"DeepSeek-V4.1-Flash-1017","choices":[{"index":0,"delta":{"role":"assistant","content":"OK"},"finish_reason":null}]}"#,
        r#"data: {"id":"chatcmpl-1","object":"chat.completion.chunk","created":1,"model":"DeepSeek-V4.1-Flash-1017","choices":[{"index":0,"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":10,"completion_tokens":2,"total_tokens":12}}"#,
        "data: [DONE]",
        "",
    ]
    .join("\n")
}

fn sse_tool_call() -> String {
    [
        r#"data: {"id":"chatcmpl-tool","object":"chat.completion.chunk","created":1,"model":"DeepSeek-V4.1-Flash-1017","choices":[{"index":0,"delta":{"role":"assistant","tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"read_file","arguments":""}}]},"finish_reason":null}]}"#,
        r#"data: {"id":"chatcmpl-tool","object":"chat.completion.chunk","created":1,"model":"DeepSeek-V4.1-Flash-1017","choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"path\":\"a.txt\"}"}}]},"finish_reason":null}]}"#,
        r#"data: {"id":"chatcmpl-tool","object":"chat.completion.chunk","created":1,"model":"DeepSeek-V4.1-Flash-1017","choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]}"#,
        "data: [DONE]",
        "",
    ]
    .join("\n")
}

fn sse_empty_legacy_function_call() -> String {
    [
        r#"data: {"choices":[{"index":0,"delta":{"content":"planned","function_call":{"name":"","arguments":""}},"finish_reason":"stop"}]}"#,
        "data: [DONE]",
        "",
    ]
    .join("\n")
}

fn sse_upstream_session_limit() -> String {
    [
        "id: 0",
        "data: ",
        "event: error",
        r#"data: {"error":{"message":"New session request rate exceeded. Please retry later or set up a custom model.","type":"UserSessionLimitExceeded","code":"403"}}"#,
        "",
        "",
    ]
    .join("\n")
}

fn sse_upstream_other_error() -> String {
    [
        "id: 0",
        "data: ",
        "event: error",
        r#"data: {"error":{"message":"upstream quota exhausted","type":"UpstreamUnavailable","code":"upstream_unavailable"}}"#,
        "",
        "",
    ]
    .join("\n")
}

fn sse_text_with_empty_data() -> String {
    [
        "data: ",
        r#"data: {"id":"chatcmpl-1","object":"chat.completion.chunk","created":1,"model":"DeepSeek-V4.1-Flash-1017","choices":[{"index":0,"delta":{"role":"assistant","content":"OK"},"finish_reason":null}]}"#,
        "data: ",
        r#"data: {"id":"chatcmpl-1","object":"chat.completion.chunk","created":1,"model":"DeepSeek-V4.1-Flash-1017","choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#,
        "data: [DONE]",
        "",
    ]
    .join("\n")
}

async fn mount_upstream_sse(upstream: &MockServer, body: String) {
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(body.into_bytes(), "text/event-stream"),
        )
        .mount(upstream)
        .await;
}

async fn start_split_sse_upstream(
    body: String,
    splits: Vec<usize>,
) -> (u16, tokio::task::JoinHandle<()>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let task = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = vec![0u8; 8192];
        let _ = stream.read(&mut request).await;
        let headers = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(headers.as_bytes()).await.unwrap();
        stream.flush().await.unwrap();

        let body_bytes = body.as_bytes();
        let mut start = 0usize;
        for end in splits.into_iter().chain(std::iter::once(body_bytes.len())) {
            let end = end.min(body_bytes.len());
            if end > start {
                stream.write_all(&body_bytes[start..end]).await.unwrap();
                stream.flush().await.unwrap();
                start = end;
            }
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        }
        stream.shutdown().await.ok();
    });
    (port, task)
}

async fn start_gateway() -> (MockServer, GatewayHandle, String) {
    let (upstream, gateway, base, _) = start_gateway_with_logger().await;
    (upstream, gateway, base)
}

async fn start_gateway_with_logger() -> (MockServer, GatewayHandle, String, Arc<Logger>) {
    let upstream = MockServer::start().await;
    let temp = tempfile::tempdir().unwrap();
    let accounts = Arc::new(AccountService::with_store(AccountStore::new(
        temp.path().join("accounts.bin"),
    )));
    accounts
        .complete_login(LoginResult {
            user_id: "u-1".to_string(),
            user_name: "alice".to_string(),
            access_token: "upstream-access".to_string(),
            refresh_token: "upstream-refresh".to_string(),
            jwt_token: "header.payload.signature".to_string(),
            expires_at: i64::MAX,
            is_real_name: true,
        })
        .unwrap();
    let logger = Arc::new(Logger::new(50));
    let gateway = GatewayHandle::start(
        accounts,
        DevEcoClient::with_base_url(upstream.uri()),
        ModelCatalog::fallback(),
        GatewayConfig {
            port: 0,
            ..GatewayConfig::default()
        },
        Arc::clone(&logger),
    )
    .await
    .unwrap();
    let base = format!("http://127.0.0.1:{}/v1", gateway.port());
    (upstream, gateway, base, logger)
}

async fn start_gateway_with_rate_limit(
    rate_limit: RateLimitPolicy,
) -> (MockServer, GatewayHandle, String, Arc<Logger>) {
    let upstream = MockServer::start().await;
    let temp = tempfile::tempdir().unwrap();
    let accounts = Arc::new(AccountService::with_store(AccountStore::new(
        temp.path().join("accounts.bin"),
    )));
    accounts
        .complete_login(LoginResult {
            user_id: "u-1".to_string(),
            user_name: "alice".to_string(),
            access_token: "upstream-access".to_string(),
            refresh_token: "upstream-refresh".to_string(),
            jwt_token: "header.payload.signature".to_string(),
            expires_at: i64::MAX,
            is_real_name: true,
        })
        .unwrap();
    let logger = Arc::new(Logger::new(50));
    let gateway = GatewayHandle::start(
        accounts,
        DevEcoClient::with_base_url(upstream.uri()),
        ModelCatalog::fallback(),
        GatewayConfig {
            port: 0,
            rate_limit,
            ..GatewayConfig::default()
        },
        Arc::clone(&logger),
    )
    .await
    .unwrap();
    let base = format!("http://127.0.0.1:{}/v1", gateway.port());
    (upstream, gateway, base, logger)
}

async fn post_chat(base: &str, stream: bool) -> reqwest::Response {
    reqwest::Client::new()
        .post(format!("{base}/chat/completions"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": stream,
            "messages": [{"role":"user","content":"Say OK"}]
        }))
        .send()
        .await
        .unwrap()
}

async fn post_responses(base: &str, stream: bool) -> reqwest::Response {
    reqwest::Client::new()
        .post(format!("{base}/responses"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": stream,
            "input": "Say OK"
        }))
        .send()
        .await
        .unwrap()
}

fn short_cooldown_policy() -> RateLimitPolicy {
    RateLimitPolicy {
        capacity: 1,
        window: std::time::Duration::from_secs(30),
        cooldown: std::time::Duration::from_millis(250),
        max_wait: std::time::Duration::from_secs(2),
        max_queued: 2,
    }
}

async fn assert_cooldown_after_rate_limit(base: &str, upstream: &MockServer) {
    let started = std::time::Instant::now();
    let second = post_chat(base, false).await;
    assert_eq!(second.status(), 200);
    let _ = second.text().await.unwrap();
    assert!(
        started.elapsed() >= std::time::Duration::from_millis(200),
        "request did not wait through the upstream rate-limit cooldown"
    );
    assert_eq!(chat_post_count(upstream).await, 2);
}

#[tokio::test]
async fn upstream_http_429_releases_slot_and_applies_cooldown() {
    let (upstream, gateway, base, _logger) =
        start_gateway_with_rate_limit(short_cooldown_policy()).await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(ResponseTemplate::new(429).set_body_json(json!({
            "errorMsg": "rate limit exceeded"
        })))
        .up_to_n_times(1)
        .mount(&upstream)
        .await;
    mount_upstream_sse(&upstream, sse_text()).await;

    let first = post_chat(&base, false).await;
    assert_eq!(first.status(), 429);
    let _ = first.text().await.unwrap();
    assert_cooldown_after_rate_limit(&base, &upstream).await;
    gateway.stop().await;
}

#[tokio::test]
async fn rate_limit_counts_each_internal_retry_attempt() {
    let (upstream, gateway, base, _logger) = start_gateway_with_rate_limit(RateLimitPolicy {
        capacity: 1,
        window: std::time::Duration::from_millis(700),
        cooldown: std::time::Duration::from_millis(100),
        max_wait: std::time::Duration::from_secs(2),
        max_queued: 1,
    })
    .await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(ResponseTemplate::new(502).set_body_json(json!({
            "errorMsg": "temporary gateway failure"
        })))
        .up_to_n_times(1)
        .mount(&upstream)
        .await;
    mount_upstream_sse(&upstream, sse_text()).await;

    let started = std::time::Instant::now();
    let response = post_chat(&base, true).await;
    assert_eq!(response.status(), 200);
    let _ = response.text().await.unwrap();
    assert!(
        started.elapsed() >= std::time::Duration::from_millis(650),
        "retry bypassed the per-attempt rate-limit reservation"
    );
    assert_eq!(chat_post_count(&upstream).await, 2);
    gateway.stop().await;
}

#[tokio::test]
async fn canceled_queued_request_releases_its_queue_slot_without_reaching_upstream() {
    let (upstream, gateway, base, _logger) = start_gateway_with_rate_limit(RateLimitPolicy {
        capacity: 1,
        window: std::time::Duration::from_millis(400),
        cooldown: std::time::Duration::from_millis(100),
        max_wait: std::time::Duration::from_secs(2),
        max_queued: 1,
    })
    .await;
    mount_upstream_sse(&upstream, sse_text()).await;

    let first = post_chat(&base, false).await;
    assert_eq!(first.status(), 200);
    let _ = first.text().await.unwrap();

    let queued_base = base.clone();
    let queued = tokio::spawn(async move {
        let response = post_chat(&queued_base, false).await;
        let _ = response.text().await;
    });
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(chat_post_count(&upstream).await, 1);
    queued.abort();
    let _ = queued.await;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    let third = post_chat(&base, false).await;
    assert_eq!(third.status(), 200);
    let _ = third.text().await.unwrap();
    assert_eq!(chat_post_count(&upstream).await, 2);
    gateway.stop().await;
}

#[tokio::test]
async fn chat_stream_sse_rate_limit_releases_slot_and_applies_cooldown() {
    let (upstream, gateway, base, _logger) =
        start_gateway_with_rate_limit(short_cooldown_policy()).await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            sse_upstream_session_limit().into_bytes(),
            "text/event-stream",
        ))
        .up_to_n_times(1)
        .mount(&upstream)
        .await;
    mount_upstream_sse(&upstream, sse_text()).await;

    let first = post_chat(&base, true).await;
    assert_eq!(first.status(), 200);
    let first_body = first.text().await.unwrap();
    assert!(first_body.contains("rate_limit_exceeded"));
    assert_cooldown_after_rate_limit(&base, &upstream).await;
    gateway.stop().await;
}

#[tokio::test]
async fn responses_stream_sse_rate_limit_releases_slot_and_applies_cooldown() {
    let (upstream, gateway, base, _logger) =
        start_gateway_with_rate_limit(short_cooldown_policy()).await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            sse_upstream_session_limit().into_bytes(),
            "text/event-stream",
        ))
        .up_to_n_times(1)
        .mount(&upstream)
        .await;
    mount_upstream_sse(&upstream, sse_text()).await;

    let first = post_responses(&base, true).await;
    assert_eq!(first.status(), 200);
    let first_body = first.text().await.unwrap();
    assert!(first_body.contains("rate_limit_exceeded"));
    assert_cooldown_after_rate_limit(&base, &upstream).await;
    gateway.stop().await;
}

#[tokio::test]
async fn non_stream_sse_rate_limit_releases_slot_and_applies_cooldown() {
    let (upstream, gateway, base, _logger) =
        start_gateway_with_rate_limit(short_cooldown_policy()).await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            sse_upstream_session_limit().into_bytes(),
            "text/event-stream",
        ))
        .up_to_n_times(1)
        .mount(&upstream)
        .await;
    mount_upstream_sse(&upstream, sse_text()).await;

    let first = post_chat(&base, false).await;
    assert_eq!(first.status(), 429);
    let first_body = first.text().await.unwrap();
    assert!(first_body.contains("rate_limit_exceeded"));
    assert_cooldown_after_rate_limit(&base, &upstream).await;
    gateway.stop().await;
}

#[tokio::test]
async fn non_stream_responses_sse_rate_limit_releases_slot_and_applies_cooldown() {
    let (upstream, gateway, base, _logger) =
        start_gateway_with_rate_limit(short_cooldown_policy()).await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            sse_upstream_session_limit().into_bytes(),
            "text/event-stream",
        ))
        .up_to_n_times(1)
        .mount(&upstream)
        .await;
    mount_upstream_sse(&upstream, sse_text()).await;

    let first = post_responses(&base, false).await;
    assert_eq!(first.status(), 429);
    let first_body = first.text().await.unwrap();
    assert!(first_body.contains("rate_limit_exceeded"));
    assert_cooldown_after_rate_limit(&base, &upstream).await;
    gateway.stop().await;
}

#[tokio::test]
async fn rate_limit_queues_request_until_window_releases() {
    let (upstream, gateway, base, _logger) = start_gateway_with_rate_limit(RateLimitPolicy {
        capacity: 1,
        window: std::time::Duration::from_secs(1),
        cooldown: std::time::Duration::from_millis(100),
        max_wait: std::time::Duration::from_secs(2),
        max_queued: 2,
    })
    .await;
    mount_upstream_sse(&upstream, sse_text()).await;
    let client = reqwest::Client::new();

    let first = client
        .post(format!("{base}/chat/completions"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": false,
            "session_id": "rate-limit-session-a",
            "messages": [{"role":"user","content":"first"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(first.status(), 200);
    let _ = first.text().await.unwrap();

    let second_base = base.clone();
    let second = tokio::spawn(async move {
        reqwest::Client::new()
            .post(format!("{second_base}/chat/completions"))
            .json(&json!({
                "model": "DeepSeek-V4.1-Flash-1017",
                "stream": false,
                "session_id": "rate-limit-session-b",
                "messages": [{"role":"user","content":"second"}]
            }))
            .send()
            .await
            .unwrap()
    });
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(chat_post_count(&upstream).await, 1);
    let second = second.await.unwrap();
    assert_eq!(second.status(), 200);
    let _ = second.text().await.unwrap();
    assert_eq!(chat_post_count(&upstream).await, 2);
    gateway.stop().await;
}

#[tokio::test]
async fn rate_limit_queue_timeout_returns_429_without_calling_upstream() {
    let (upstream, gateway, base, logger) = start_gateway_with_rate_limit(RateLimitPolicy {
        capacity: 1,
        window: std::time::Duration::from_secs(10),
        cooldown: std::time::Duration::from_secs(1),
        max_wait: std::time::Duration::from_millis(150),
        max_queued: 1,
    })
    .await;
    mount_upstream_sse(&upstream, sse_text()).await;
    let client = reqwest::Client::new();

    let first = client
        .post(format!("{base}/chat/completions"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": false,
            "messages": [{"role":"user","content":"first"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(first.status(), 200);
    let _ = first.text().await.unwrap();

    let second = client
        .post(format!("{base}/chat/completions"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": false,
            "messages": [{"role":"user","content":"second"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(second.status(), 429);
    let retry_after = second
        .headers()
        .get("retry-after")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .expect("queue timeout should include Retry-After");
    assert!(retry_after >= 1);
    let body: Value = second.json().await.unwrap();
    assert_eq!(body["error"]["code"], "rate_limit_exceeded");
    assert_eq!(body["error"]["retryable"], true);
    assert_eq!(chat_post_count(&upstream).await, 1);

    let messages = request_log_messages(&logger);
    assert!(messages.iter().any(|message| {
        message.starts_with("gateway request queued; protocol=chat model=DeepSeek-V4.1-Flash-1017")
            && message.contains("waited=")
    }));
    assert!(messages.iter().any(|message| {
        message.starts_with("gateway request failed; protocol=chat")
            && message.ends_with(" reason=rate_limit_exceeded")
    }));
    gateway.stop().await;
}

fn request_log_messages(logger: &Logger) -> Vec<String> {
    logger
        .recent(200)
        .into_iter()
        .filter(|entry| entry.message.starts_with("gateway request "))
        .map(|entry| entry.message)
        .collect()
}

#[tokio::test]
async fn models_endpoint_is_public_and_lists_catalog() {
    let (_upstream, gateway, base, logger) = start_gateway_with_logger().await;
    let response = reqwest::get(format!("{base}/models")).await.unwrap();
    let status = response.status();
    let response_text = response.text().await.unwrap();
    assert_eq!(status, 200, "gateway body: {response_text}");
    let body: Value = serde_json::from_str(&response_text).unwrap();
    assert_eq!(body["object"], "list");
    assert_eq!(body["data"][0]["id"], "DeepSeek-V4.1-Flash-1017");
    assert!(request_log_messages(&logger).is_empty());
    gateway.stop().await;
}

#[tokio::test]
async fn non_stream_chat_normalizes_role_and_injects_dev_headers() {
    let (upstream, gateway, base) = start_gateway().await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .and(header("authorization", "Bearer upstream-access"))
        .and(header_exists("x-deveco-task"))
        .and(header_exists("chat-id"))
        .and(header("lang", "en"))
        .and(body_partial_json(json!({
            "stream": true,
            "model": "DeepSeek-V4.1-Flash-1017",
            "messages": [{"role": "system", "content": "Be brief"}]
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(sse_text().into_bytes(), "text/event-stream"),
        )
        .expect(1)
        .mount(&upstream)
        .await;

    let response = reqwest::Client::new()
        .post(format!("{base}/chat/completions"))
        .bearer_auth("arbitrary-client-key")
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": false,
            "messages": [{"role":"developer","content":"Be brief"}]
        }))
        .send()
        .await
        .unwrap();
    let status = response.status();
    let response_text = response.text().await.unwrap();
    assert_eq!(status, 200, "gateway body: {response_text}");
    let body: Value = serde_json::from_str(&response_text).unwrap();
    assert_eq!(body["choices"][0]["message"]["content"], "OK");
    gateway.stop().await;
}

#[tokio::test]
async fn streaming_chat_preserves_sse() {
    let (upstream, gateway, base) = start_gateway().await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .and(header_exists("session-id"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(sse_text().into_bytes(), "text/event-stream"),
        )
        .mount(&upstream)
        .await;

    let response = reqwest::Client::new()
        .post(format!("{base}/chat/completions"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": true,
            "messages": [{"role":"user","content":"Say OK"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert!(response
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with("text/event-stream"));
    let body = response.text().await.unwrap();
    assert!(body.contains("\"content\":\"OK\""));
    assert!(body.contains("[DONE]"));
    gateway.stop().await;
}

#[tokio::test]
async fn chat_conversation_synthesizes_stable_deveco_session_headers() {
    let (upstream, gateway, base) = start_gateway().await;
    mount_upstream_sse(&upstream, sse_text()).await;
    let client = reqwest::Client::builder()
        .user_agent("DSHarness/2.4.0")
        .build()
        .unwrap();

    for messages in [
        json!([{"role":"user","content":"first question"}]),
        json!([
            {"role":"user","content":"first question"},
            {"role":"assistant","content":"answer"},
            {"role":"user","content":"follow up"}
        ]),
    ] {
        let response = client
            .post(format!("{base}/chat/completions"))
            .json(&json!({
                "model": "DeepSeek-V4.1-Flash-1017",
                "stream": true,
                "messages": messages
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let _ = response.text().await.unwrap();
    }

    let requests = upstream
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|request| request.url.path() == "/sse/codeGenie/maas/v2/chat/completions")
        .collect::<Vec<_>>();
    assert_eq!(requests.len(), 2);
    let header = |request: &wiremock::Request, name: &str| {
        request
            .headers
            .get(name)
            .unwrap_or_else(|| panic!("missing header {name}"))
            .to_str()
            .unwrap()
            .to_string()
    };
    let first = &requests[0];
    let second = &requests[1];
    assert_eq!(header(first, "session-id"), header(second, "session-id"));
    assert_eq!(
        header(first, "x-deveco-session"),
        header(second, "x-deveco-session")
    );
    assert_eq!(
        header(first, "session-id"),
        header(first, "x-deveco-session")
    );
    assert_eq!(header(first, "chat-id"), header(second, "chat-id"));
    assert_eq!(
        header(first, "x-deveco-project"),
        header(second, "x-deveco-project")
    );
    assert_ne!(
        header(first, "x-deveco-task"),
        header(second, "x-deveco-task")
    );
    assert!(header(first, "session-id").starts_with("ses_"));
    assert_eq!(header(first, "chat-id").len(), 32);
    assert!(header(first, "chat-id")
        .chars()
        .all(|character| character.is_ascii_hexdigit() && !character.is_ascii_uppercase()));
    assert!(header(first, "x-deveco-task").starts_with("msg_"));
    let project_id = header(first, "x-deveco-project");
    assert_eq!(project_id.len(), 40);
    assert!(project_id
        .chars()
        .all(|character| character.is_ascii_hexdigit() && !character.is_ascii_uppercase()));
    assert_eq!(header(first, "x-deveco-client"), "deveco-code@0.3.1-stable");
    assert_eq!(header(first, "user-agent"), "deveco/0.3.1-stable");
    assert_eq!(header(first, "lang"), "en");
    for request in &requests {
        let body: Value = serde_json::from_slice(&request.body).unwrap();
        assert_eq!(body["stream"], true);
        assert_eq!(body["stream_options"]["include_usage"], true);
    }
    gateway.stop().await;
}

#[tokio::test]
async fn streaming_chat_logs_one_start_and_completion_without_prompt_content() {
    let (upstream, gateway, base, logger) = start_gateway_with_logger().await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(sse_text().into_bytes(), "text/event-stream"),
        )
        .mount(&upstream)
        .await;

    let response = reqwest::Client::new()
        .post(format!("{base}/chat/completions"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": true,
            "messages": [{"role":"user","content":"private prompt marker"}]
        }))
        .send()
        .await
        .unwrap();
    let _ = response.text().await.unwrap();

    let messages = request_log_messages(&logger);
    assert_eq!(messages.len(), 2);
    assert_eq!(
        messages[0],
        "gateway request started; protocol=chat model=DeepSeek-V4.1-Flash-1017 stream=true"
    );
    assert!(messages[1].starts_with(
        "gateway request completed; protocol=chat model=DeepSeek-V4.1-Flash-1017 stream=true status=200 result=completed elapsed="
    ));
    assert!(messages
        .iter()
        .all(|message| !message.contains("private prompt marker")));
    assert!(messages
        .iter()
        .all(|message| !message.contains("private-session-marker")));
    gateway.stop().await;
}

#[tokio::test]
async fn non_stream_responses_logs_protocol_and_completion() {
    let (upstream, gateway, base, logger) = start_gateway_with_logger().await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(sse_text().into_bytes(), "text/event-stream"),
        )
        .mount(&upstream)
        .await;

    let response = reqwest::Client::new()
        .post(format!("{base}/responses"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "input": "responses private marker",
            "stream": false
        }))
        .send()
        .await
        .unwrap();
    let _ = response.text().await.unwrap();

    let messages = request_log_messages(&logger);
    assert_eq!(messages.len(), 2);
    assert_eq!(
        messages[0],
        "gateway request started; protocol=responses model=DeepSeek-V4.1-Flash-1017 stream=false"
    );
    assert!(messages[1].starts_with(
        "gateway request completed; protocol=responses model=DeepSeek-V4.1-Flash-1017 stream=false status=200 result=completed elapsed="
    ));
    assert!(messages
        .iter()
        .all(|message| !message.contains("responses private marker")));
    gateway.stop().await;
}

#[tokio::test]
async fn non_stream_aggregation_preserves_tool_calls() {
    let (upstream, gateway, base) = start_gateway().await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_raw(sse_tool_call().into_bytes(), "text/event-stream"),
        )
        .mount(&upstream)
        .await;

    let response = reqwest::Client::new()
        .post(format!("{base}/chat/completions"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": false,
            "messages": [{"role":"user","content":"Read a.txt"}],
            "tools": [{
                "type":"function",
                "function":{
                    "name":"read_file",
                    "parameters":{"type":"object","properties":{"path":{"type":"string"}}}
                }
            }]
        }))
        .send()
        .await
        .unwrap();
    let status = response.status();
    let response_text = response.text().await.unwrap();
    assert_eq!(status, 200, "gateway body: {response_text}");
    let body: Value = serde_json::from_str(&response_text).unwrap();
    let tool = &body["choices"][0]["message"]["tool_calls"][0];
    assert_eq!(tool["id"], "call_1");
    assert_eq!(tool["function"]["name"], "read_file");
    assert_eq!(tool["function"]["arguments"], "{\"path\":\"a.txt\"}");
    gateway.stop().await;
}

#[tokio::test]
async fn non_stream_aggregation_ignores_empty_legacy_function_call() {
    let (upstream, gateway, base) = start_gateway().await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            sse_empty_legacy_function_call().into_bytes(),
            "text/event-stream",
        ))
        .mount(&upstream)
        .await;

    let response = reqwest::Client::new()
        .post(format!("{base}/chat/completions"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": false,
            "messages": [{"role":"user","content":"Say planned"}]
        }))
        .send()
        .await
        .unwrap();
    let status = response.status();
    let response_text = response.text().await.unwrap();
    assert_eq!(status, 200, "gateway body: {response_text}");
    let body: Value = serde_json::from_str(&response_text).unwrap();
    assert_eq!(body["choices"][0]["message"]["content"], "planned");
    assert_eq!(body["choices"][0]["finish_reason"], "stop");
    assert!(body["choices"][0]["message"].get("function_call").is_none());
    gateway.stop().await;
}

#[tokio::test]
async fn responses_endpoint_translates_to_chat_and_back() {
    let (upstream, gateway, base) = start_gateway().await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(sse_text().into_bytes(), "text/event-stream"),
        )
        .mount(&upstream)
        .await;

    let response = reqwest::Client::new()
        .post(format!("{base}/responses"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "input": "Say OK",
            "stream": false
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body: Value = response.json().await.unwrap();
    assert!(body.to_string().contains("OK"));
    gateway.stop().await;
}

#[tokio::test]
async fn responses_endpoint_streams_response_events() {
    let (upstream, gateway, base) = start_gateway().await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(sse_text().into_bytes(), "text/event-stream"),
        )
        .mount(&upstream)
        .await;

    let response = reqwest::Client::new()
        .post(format!("{base}/responses"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "input": "Say OK",
            "stream": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert!(response
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with("text/event-stream"));
    let body = response.text().await.unwrap();
    assert!(body.contains("response.output_text.delta"));
    assert!(body.contains("OK"));
    assert!(body.contains("response.completed"));
    gateway.stop().await;
}

#[tokio::test]
async fn responses_previous_response_id_reuses_synthesized_session() {
    let (upstream, gateway, base) = start_gateway().await;
    mount_upstream_sse(&upstream, sse_text()).await;

    let first = reqwest::Client::new()
        .post(format!("{base}/responses"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "input": "first question",
            "prompt_cache_key": "conversation-cache-key",
            "stream": false
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(first.status(), 200);
    let first_body: Value = first.json().await.unwrap();
    let response_id = first_body["id"].as_str().unwrap().to_string();

    let second = reqwest::Client::new()
        .post(format!("{base}/responses"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "input": [
                {"role":"user","content":"first question"},
                {"role":"assistant","content":"answer"},
                {"role":"user","content":"follow up"}
            ],
            "previous_response_id": response_id,
            "stream": false
        }))
        .send()
        .await
        .unwrap();
    let second_status = second.status();
    let second_text = second.text().await.unwrap();
    assert_eq!(second_status, 200, "{second_text}");

    let requests = upstream
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|request| request.url.path() == "/sse/codeGenie/maas/v2/chat/completions")
        .collect::<Vec<_>>();
    assert_eq!(requests.len(), 2);
    let header = |request: &wiremock::Request, name: &str| {
        request
            .headers
            .get(name)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(
        header(&requests[0], "session-id"),
        header(&requests[1], "session-id")
    );
    assert_eq!(
        header(&requests[0], "chat-id"),
        header(&requests[1], "chat-id")
    );
    assert_eq!(
        header(&requests[0], "x-deveco-project"),
        header(&requests[1], "x-deveco-project")
    );
    assert_ne!(
        header(&requests[0], "x-deveco-task"),
        header(&requests[1], "x-deveco-task")
    );
    gateway.stop().await;
}

#[tokio::test]
async fn responses_stream_ignores_empty_legacy_function_call() {
    let (upstream, gateway, base) = start_gateway().await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            sse_empty_legacy_function_call().into_bytes(),
            "text/event-stream",
        ))
        .mount(&upstream)
        .await;

    let response = reqwest::Client::new()
        .post(format!("{base}/responses"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "input": "Say planned",
            "stream": true
        }))
        .send()
        .await
        .unwrap();
    let status = response.status();
    let body = response.text().await.unwrap();
    assert_eq!(status, 200, "gateway body: {body}");
    assert!(body.contains("planned"));
    assert!(body.contains("response.completed"));
    assert!(!body.contains("function_call"));
    assert!(!body.contains("response.failed"));
    gateway.stop().await;
}

#[tokio::test]
async fn foreign_browser_origin_is_rejected() {
    let (_upstream, gateway, base) = start_gateway().await;
    let response = reqwest::Client::new()
        .post(format!("{base}/chat/completions"))
        .header("origin", "https://evil.example")
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "messages": [{"role":"user","content":"hello"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);
    gateway.stop().await;
}

#[tokio::test]
async fn rejected_token_is_refreshed_and_retried_once() {
    let upstream = MockServer::start().await;
    let temp = tempfile::tempdir().unwrap();
    let accounts = Arc::new(AccountService::with_store(AccountStore::new(
        temp.path().join("accounts.bin"),
    )));
    accounts
        .complete_login(LoginResult {
            user_id: "u-1".to_string(),
            user_name: "alice".to_string(),
            access_token: "stale-token".to_string(),
            refresh_token: "stale-refresh".to_string(),
            jwt_token: "header.payload.signature".to_string(),
            expires_at: i64::MAX,
            is_real_name: true,
        })
        .unwrap();

    Mock::given(method("GET"))
        .and(path("/authrouter/auth/api/jwToken/check"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": true,
            "userInfo": {
                "accessToken": "fresh-token",
                "refreshToken": "fresh-refresh",
                "nationalCode": "CN",
                "realName": "true"
            }
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .and(header("authorization", "Bearer stale-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "errorCode": 4016,
            "errorMsg": "invalid accessToken."
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .and(header("authorization", "Bearer fresh-token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(sse_text().into_bytes(), "text/event-stream"),
        )
        .expect(1)
        .mount(&upstream)
        .await;
    let gateway = GatewayHandle::start(
        accounts,
        DevEcoClient::with_base_url(upstream.uri()),
        ModelCatalog::fallback(),
        GatewayConfig {
            port: 0,
            ..GatewayConfig::default()
        },
        Arc::new(Logger::new(20)),
    )
    .await
    .unwrap();
    let response = reqwest::Client::new()
        .post(format!(
            "http://127.0.0.1:{}/v1/chat/completions",
            gateway.port()
        ))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": false,
            "messages": [{"role":"user","content":"Say OK"}]
        }))
        .send()
        .await
        .unwrap();
    let status = response.status();
    let response_text = response.text().await.unwrap();
    assert_eq!(status, 200, "gateway body: {response_text}");
    let body: Value = serde_json::from_str(&response_text).unwrap();
    assert_eq!(body["choices"][0]["message"]["content"], "OK");
    let requests = upstream.received_requests().await.unwrap();
    let refresh_request = requests
        .iter()
        .find(|request| request.method == "GET")
        .unwrap();
    assert_eq!(
        refresh_request.headers.get("jwtToken").unwrap(),
        "header.payload.signature"
    );
    assert_eq!(refresh_request.headers.get("refresh").unwrap(), "true");
    gateway.stop().await;
}

#[tokio::test]
async fn rejected_refresh_token_marks_account_expired() {
    let upstream = MockServer::start().await;
    let temp = tempfile::tempdir().unwrap();
    let accounts = Arc::new(AccountService::with_store(AccountStore::new(
        temp.path().join("accounts.bin"),
    )));
    accounts
        .complete_login(LoginResult {
            user_id: "u-1".to_string(),
            user_name: "alice".to_string(),
            access_token: "expired-token".to_string(),
            refresh_token: "old-refresh".to_string(),
            jwt_token: "revoked-jwt".to_string(),
            expires_at: 0,
            is_real_name: true,
        })
        .unwrap();

    Mock::given(method("GET"))
        .and(path("/authrouter/auth/api/jwToken/check"))
        .and(header("jwtToken", "revoked-jwt"))
        .and(header("refresh", "true"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": false
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    let gateway = GatewayHandle::start(
        Arc::clone(&accounts),
        DevEcoClient::with_base_url(upstream.uri()),
        ModelCatalog::fallback(),
        GatewayConfig {
            port: 0,
            ..GatewayConfig::default()
        },
        Arc::new(Logger::new(20)),
    )
    .await
    .unwrap();

    let response = reqwest::Client::new()
        .post(format!(
            "http://127.0.0.1:{}/v1/chat/completions",
            gateway.port()
        ))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "messages": [{"role":"user","content":"Say OK"}]
        }))
        .send()
        .await
        .unwrap();

    assert_eq!(response.status(), 401);
    assert_eq!(accounts.status().state, AccountState::Expired);
    assert!(accounts.accounts().is_empty());
    assert!(accounts.access_token_for("alice").is_none());
    gateway.stop().await;
}

#[tokio::test]
async fn second_rejected_access_token_marks_account_expired() {
    let upstream = MockServer::start().await;
    let temp = tempfile::tempdir().unwrap();
    let accounts = Arc::new(AccountService::with_store(AccountStore::new(
        temp.path().join("accounts.bin"),
    )));
    accounts
        .complete_login(LoginResult {
            user_id: "u-1".to_string(),
            user_name: "alice".to_string(),
            access_token: "stale-token".to_string(),
            refresh_token: "old-refresh".to_string(),
            jwt_token: "valid-jwt".to_string(),
            expires_at: i64::MAX,
            is_real_name: true,
        })
        .unwrap();

    Mock::given(method("GET"))
        .and(path("/authrouter/auth/api/jwToken/check"))
        .and(header("jwtToken", "valid-jwt"))
        .and(header("refresh", "true"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": true,
            "userInfo": {
                "accessToken": "still-rejected-token",
                "refreshToken": "fresh-refresh",
                "nationalCode": "CN",
                "realName": "true"
            }
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "errorCode": 4016,
            "errorMsg": "invalid accessToken."
        })))
        .expect(2)
        .mount(&upstream)
        .await;
    let gateway = GatewayHandle::start(
        Arc::clone(&accounts),
        DevEcoClient::with_base_url(upstream.uri()),
        ModelCatalog::fallback(),
        GatewayConfig {
            port: 0,
            ..GatewayConfig::default()
        },
        Arc::new(Logger::new(20)),
    )
    .await
    .unwrap();

    let response = reqwest::Client::new()
        .post(format!(
            "http://127.0.0.1:{}/v1/chat/completions",
            gateway.port()
        ))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "messages": [{"role":"user","content":"Say OK"}]
        }))
        .send()
        .await
        .unwrap();

    assert_eq!(response.status(), 401);
    assert_eq!(accounts.status().state, AccountState::Expired);
    assert!(accounts.accounts().is_empty());
    assert!(accounts.access_token_for("alice").is_none());
    gateway.stop().await;
}

#[tokio::test]
async fn trace_all_policy_records_full_headers_and_gateway_exchange() {
    let upstream = MockServer::start().await;
    let temp = tempfile::tempdir().unwrap();
    let accounts = Arc::new(AccountService::with_store(AccountStore::new(
        temp.path().join("accounts.bin"),
    )));
    accounts
        .complete_login(LoginResult {
            user_id: "u-1".to_string(),
            user_name: "alice".to_string(),
            access_token: "upstream-secret".to_string(),
            refresh_token: "upstream-refresh".to_string(),
            jwt_token: "header.payload.signature".to_string(),
            expires_at: i64::MAX,
            is_real_name: true,
        })
        .unwrap();
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(sse_text().into_bytes(), "text/event-stream"),
        )
        .mount(&upstream)
        .await;
    let trace_root = temp.path().join("trace");
    let trace_store = HttpTraceStore::new(&trace_root);
    let gateway = GatewayHandle::start_with_trace(
        accounts,
        DevEcoClient::with_base_url(upstream.uri()),
        ModelCatalog::fallback(),
        GatewayConfig {
            port: 0,
            ..GatewayConfig::default()
        },
        Arc::new(Logger::new(20)),
        trace_store.clone(),
        HttpLogFilter::All,
    )
    .await
    .unwrap();
    let response = reqwest::Client::new()
        .post(format!(
            "http://127.0.0.1:{}/v1/chat/completions",
            gateway.port()
        ))
        .bearer_auth("client-secret")
        .header("cookie", "sid=cookie-secret")
        .header("user-agent", "deepseek-harness/0.2.2")
        .header("x-session-affinity", "harness-session")
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": false,
            "messages": [{"role":"user","content":"Say OK"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let _ = response.bytes().await.unwrap();

    let traces = trace_store.list(10).unwrap();
    assert_eq!(traces.len(), 1);
    let paths = trace_store.record_paths(&traces[0].id).unwrap();
    let text = format!(
        "{}{}",
        std::fs::read_to_string(paths.request).unwrap(),
        std::fs::read_to_string(paths.response).unwrap()
    );
    assert!(text.contains("CLIENT REQUEST HEADERS"));
    assert!(text.contains("UPSTREAM REQUEST HEADERS"));
    assert!(text.contains("authorization: Bearer client-secret"));
    assert!(text.contains("cookie: sid=cookie-secret"));
    assert!(text.contains("user-agent: deepseek-harness/0.2.2"));
    assert!(text.contains("x-session-affinity: harness-session"));
    assert!(text.contains("authorization: Bearer upstream-secret"));
    assert!(text.contains("Session-Id: ses_"));
    assert!(text.contains("x-deveco-session: ses_"));
    assert!(text.contains("Chat-Id: "));
    assert!(text.contains("x-deveco-task: msg_"));
    assert!(text.contains("x-deveco-project: "));
    assert!(text.contains("x-deveco-client: deveco-code@0.3.1-stable"));
    assert!(text.contains("User-Agent: deveco/0.3.1-stable"));
    assert!(text.contains("lang: en"));
    assert!(text.contains("OK"));
    gateway.stop().await;
}

#[tokio::test]
async fn trace_records_client_and_upstream_headers_on_failure() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "errorMsg": "bad upstream request"
        })))
        .mount(&upstream)
        .await;
    let (gateway, base, _logger, trace_store, _temp) =
        start_gateway_with_trace_url(upstream.uri()).await;

    let response = reqwest::Client::new()
        .post(format!("{base}/chat/completions"))
        .bearer_auth("client-failure")
        .header("x-session-affinity", "failure-session")
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": false,
            "messages": [{"role":"user","content":"fail trace"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
    let _ = response.text().await.unwrap();

    let traces = trace_store.list(10).unwrap();
    assert_eq!(traces.len(), 1);
    let path = trace_store.record_paths(&traces[0].id).unwrap().request;
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.contains("CLIENT REQUEST HEADERS"));
    assert!(text.contains("authorization: Bearer client-failure"));
    assert!(text.contains("x-session-affinity: failure-session"));
    assert!(text.contains("UPSTREAM REQUEST HEADERS"));
    assert!(text.contains("authorization: Bearer upstream-access"));
    assert!(text.contains("Session-Id: ses_"));
    gateway.stop().await;
}

async fn start_gateway_with_trace(
    sse_body: String,
) -> (
    MockServer,
    GatewayHandle,
    String,
    Arc<Logger>,
    HttpTraceStore,
    tempfile::TempDir,
) {
    let upstream = MockServer::start().await;
    mount_upstream_sse(&upstream, sse_body).await;
    let (gateway, base, logger, trace_store, temp) =
        start_gateway_with_trace_url(upstream.uri()).await;
    (upstream, gateway, base, logger, trace_store, temp)
}

async fn start_gateway_with_trace_url(
    upstream_base_url: String,
) -> (
    GatewayHandle,
    String,
    Arc<Logger>,
    HttpTraceStore,
    tempfile::TempDir,
) {
    let temp = tempfile::tempdir().unwrap();
    let accounts = Arc::new(AccountService::with_store(AccountStore::new(
        temp.path().join("accounts.bin"),
    )));
    accounts
        .complete_login(LoginResult {
            user_id: "u-1".to_string(),
            user_name: "alice".to_string(),
            access_token: "upstream-access".to_string(),
            refresh_token: "upstream-refresh".to_string(),
            jwt_token: "header.payload.signature".to_string(),
            expires_at: i64::MAX,
            is_real_name: true,
        })
        .unwrap();
    let logger = Arc::new(Logger::new(50));
    let trace_store = HttpTraceStore::new(temp.path().join("trace"));
    let gateway = GatewayHandle::start_with_trace(
        accounts,
        DevEcoClient::with_base_url(upstream_base_url),
        ModelCatalog::fallback(),
        GatewayConfig {
            port: 0,
            ..GatewayConfig::default()
        },
        Arc::clone(&logger),
        trace_store.clone(),
        HttpLogFilter::All,
    )
    .await
    .unwrap();
    let base = format!("http://127.0.0.1:{}/v1", gateway.port());
    (gateway, base, logger, trace_store, temp)
}

#[tokio::test]
async fn responses_stream_reports_upstream_session_limit_without_json_parse_error() {
    let (_upstream, gateway, base, logger, trace_store, _temp) =
        start_gateway_with_trace(sse_upstream_session_limit()).await;
    let response = reqwest::Client::new()
        .post(format!("{base}/responses"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "input": "Say OK",
            "stream": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = response.text().await.unwrap();
    assert!(body.contains("event: response.failed"), "{body}");
    assert!(body.contains("rate_limit_exceeded"), "{body}");
    assert!(body.contains("New session request rate exceeded"), "{body}");
    assert!(!body.contains("invalid upstream SSE JSON"), "{body}");

    let messages = request_log_messages(&logger);
    assert!(messages.iter().any(|message| {
        message.starts_with(
            "gateway request failed; protocol=responses model=DeepSeek-V4.1-Flash-1017 stream=true status=200 result=failed elapsed=",
        ) && message.ends_with(" reason=rate_limit_exceeded")
    }));
    let traces = trace_store.list(10).unwrap();
    assert_eq!(traces.len(), 1);
    assert_eq!(traces[0].result, "failed");
    assert_eq!(traces[0].status, 200);
    gateway.stop().await;
}

#[tokio::test]
async fn non_stream_paths_return_429_for_upstream_session_limit() {
    for (endpoint, body_json) in [
        (
            "/responses",
            json!({"model": "DeepSeek-V4.1-Flash-1017", "input": "Say OK", "stream": false}),
        ),
        (
            "/chat/completions",
            json!({"model": "DeepSeek-V4.1-Flash-1017", "stream": false, "messages": [{"role":"user","content":"Say OK"}]}),
        ),
    ] {
        let (_upstream, gateway, base, logger, _trace_store, _temp) =
            start_gateway_with_trace(sse_upstream_session_limit()).await;
        let response = reqwest::Client::new()
            .post(format!("{base}{endpoint}"))
            .json(&body_json)
            .send()
            .await
            .unwrap();
        let status = response.status();
        let text = response.text().await.unwrap();
        assert_eq!(status, 429, "endpoint={endpoint} body={text}");
        let body: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(body["error"]["code"], "rate_limit_exceeded");
        assert_eq!(body["error"]["retryable"], true);
        assert!(body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("New session request rate exceeded"));
        assert!(request_log_messages(&logger).iter().any(|message| {
            message.contains("status=200 result=failed elapsed=")
                && message.ends_with(" reason=rate_limit_exceeded")
        }));
        gateway.stop().await;
    }
}

#[tokio::test]
async fn chat_stream_reports_upstream_session_limit_as_openai_error_event() {
    let (_upstream, gateway, base, logger, _trace_store, _temp) =
        start_gateway_with_trace(sse_upstream_session_limit()).await;
    let response = reqwest::Client::new()
        .post(format!("{base}/chat/completions"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": true,
            "messages": [{"role":"user","content":"Say OK"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = response.text().await.unwrap();
    assert!(body.contains("rate_limit_exceeded"), "{body}");
    assert!(!body.contains("UserSessionLimitExceeded"), "{body}");
    assert!(!body.contains("invalid upstream SSE JSON"), "{body}");
    let mut events = body
        .lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .filter(|payload| !payload.is_empty());
    let error_event: Value = serde_json::from_str(events.next().unwrap()).unwrap();
    assert_eq!(error_event["error"]["code"], "rate_limit_exceeded");
    assert_eq!(error_event["error"]["retryable"], true);
    assert!(error_event["error"]["message"]
        .as_str()
        .unwrap()
        .contains("New session request rate exceeded"));
    assert_eq!(events.next(), Some("[DONE]"));
    assert!(request_log_messages(&logger).iter().any(|message| {
        message.starts_with(
            "gateway request failed; protocol=chat model=DeepSeek-V4.1-Flash-1017 stream=true status=200 result=failed elapsed=",
        ) && message.ends_with(" reason=rate_limit_exceeded")
    }));
    gateway.stop().await;
}

#[tokio::test]
async fn chat_stream_drops_upstream_error_frame_split_across_chunks() {
    let upstream_body = sse_upstream_session_limit();
    let event_split = upstream_body.find("event: error\n").unwrap() + "event: error\n".len();
    let json_split = upstream_body.find("UserSessionLimitExceeded").unwrap() + "UserSession".len();
    let (port, upstream_task) =
        start_split_sse_upstream(upstream_body, vec![event_split, json_split]).await;
    let (gateway, base, logger, trace_store, _temp) =
        start_gateway_with_trace_url(format!("http://127.0.0.1:{port}")).await;

    let response = reqwest::Client::new()
        .post(format!("{base}/chat/completions"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": true,
            "messages": [{"role":"user","content":"Say OK"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = response.text().await.unwrap();
    assert!(!body.contains("id: 0"), "{body}");
    assert!(!body.contains("event: error"), "{body}");
    assert!(!body.contains("UserSessionLimitExceeded"), "{body}");

    let events = body
        .lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .filter(|payload| !payload.is_empty())
        .collect::<Vec<_>>();
    assert_eq!(events.len(), 2, "{body}");
    let error_event: Value = serde_json::from_str(events[0]).unwrap();
    assert_eq!(error_event["error"]["code"], "rate_limit_exceeded");
    assert_eq!(error_event["error"]["retryable"], true);
    assert!(error_event["error"]["message"]
        .as_str()
        .unwrap()
        .contains("New session request rate exceeded"));
    assert_eq!(events[1], "[DONE]");
    assert!(request_log_messages(&logger).iter().any(|message| message
        .starts_with("gateway request failed; protocol=chat model=DeepSeek-V4.1-Flash-1017 stream=true status=200 result=failed elapsed=")));
    let traces = trace_store.list(10).unwrap();
    assert_eq!(traces.len(), 1);
    assert_eq!(traces[0].result, "failed");
    assert_eq!(traces[0].status, 200);

    upstream_task.await.unwrap();
    gateway.stop().await;
}

#[tokio::test]
async fn chat_stream_preserves_normal_frame_split_across_chunks() {
    let upstream_body = concat!(
        r#"data: {"id":"chatcmpl-split","object":"chat.completion.chunk","created":1,"model":"DeepSeek-V4.1-Flash-1017","choices":[{"index":0,"delta":{"content":"recovered"},"finish_reason":"stop"}]}"#,
        "\n\ndata: [DONE]\n\n"
    )
    .to_string();
    let field_split = "data:".len();
    let json_split = upstream_body.find("recovered").unwrap() + "reco".len();
    let (port, upstream_task) =
        start_split_sse_upstream(upstream_body.clone(), vec![field_split, json_split]).await;
    let (gateway, base, logger, trace_store, _temp) =
        start_gateway_with_trace_url(format!("http://127.0.0.1:{port}")).await;

    let response = reqwest::Client::new()
        .post(format!("{base}/chat/completions"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": true,
            "messages": [{"role":"user","content":"Say OK"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = response.text().await.unwrap();
    assert_eq!(body, upstream_body);
    assert!(request_log_messages(&logger).iter().any(|message| message
        .starts_with("gateway request completed; protocol=chat model=DeepSeek-V4.1-Flash-1017 stream=true status=200 result=completed elapsed=")));
    let traces = trace_store.list(10).unwrap();
    assert_eq!(traces.len(), 1);
    assert_eq!(traces[0].result, "completed");

    upstream_task.await.unwrap();
    gateway.stop().await;
}

#[tokio::test]
async fn empty_data_lines_do_not_break_normal_streams() {
    let (upstream, gateway, base) = start_gateway().await;
    mount_upstream_sse(&upstream, sse_text_with_empty_data()).await;

    let responses = reqwest::Client::new()
        .post(format!("{base}/responses"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "input": "Say OK",
            "stream": true
        }))
        .send()
        .await
        .unwrap();
    let body = responses.text().await.unwrap();
    assert!(body.contains("response.completed"), "{body}");

    let chat = reqwest::Client::new()
        .post(format!("{base}/chat/completions"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": false,
            "messages": [{"role":"user","content":"Say OK"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(chat.status(), 200);
    let chat_body: Value = chat.json().await.unwrap();
    assert_eq!(chat_body["choices"][0]["message"]["content"], "OK");
    gateway.stop().await;
}

#[tokio::test]
async fn non_rate_limit_upstream_error_keeps_original_code_and_status() {
    let (_upstream, gateway, base, _logger, _trace_store, _temp) =
        start_gateway_with_trace(sse_upstream_other_error()).await;

    let response = reqwest::Client::new()
        .post(format!("{base}/responses"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "input": "Say OK",
            "stream": false
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 502);
    let body: Value = response.json().await.unwrap();
    assert_eq!(body["error"]["code"], "upstream_invalid_response");
    assert!(body["error"]["message"]
        .as_str()
        .unwrap()
        .contains("upstream quota exhausted"));
    assert!(!body["error"]["message"]
        .as_str()
        .unwrap()
        .contains("rate_limit_exceeded"));
    gateway.stop().await;
}

#[tokio::test]
async fn streaming_chat_retries_502_then_succeeds() {
    let (upstream, gateway, base, logger) = start_gateway_with_logger().await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(ResponseTemplate::new(502).set_body_json(json!({
            "errorMsg": "temporary gateway failure"
        })))
        .up_to_n_times(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(sse_text().into_bytes(), "text/event-stream"),
        )
        .mount(&upstream)
        .await;

    let response = reqwest::Client::new()
        .post(format!("{base}/chat/completions"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": true,
            "messages": [{"role":"user","content":"Say OK"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = response.text().await.unwrap();
    assert!(body.contains("\"content\":\"OK\""));
    assert_eq!(chat_post_count(&upstream).await, 2);
    let request_logs = request_log_messages(&logger);
    assert_eq!(request_logs.len(), 2);
    assert!(request_logs[1].starts_with(
        "gateway request completed; protocol=chat model=DeepSeek-V4.1-Flash-1017 stream=true status=200 result=completed elapsed="
    ));
    gateway.stop().await;
}

#[tokio::test]
async fn non_stream_chat_retries_503_then_aggregates_sse() {
    let (upstream, gateway, base) = start_gateway().await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(ResponseTemplate::new(503).set_body_json(json!({
            "errorMsg": "temporarily unavailable"
        })))
        .up_to_n_times(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(sse_text().into_bytes(), "text/event-stream"),
        )
        .mount(&upstream)
        .await;

    let response = reqwest::Client::new()
        .post(format!("{base}/chat/completions"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": false,
            "messages": [{"role":"user","content":"Say OK"}]
        }))
        .send()
        .await
        .unwrap();
    let status = response.status();
    let text = response.text().await.unwrap();
    assert_eq!(status, 200, "gateway body: {text}");
    let body: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(body["choices"][0]["message"]["content"], "OK");
    assert_eq!(chat_post_count(&upstream).await, 2);
    gateway.stop().await;
}

#[tokio::test]
async fn chat_stops_after_three_retryable_statuses_and_preserves_error_contract() {
    let (upstream, gateway, base) = start_gateway().await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(
            ResponseTemplate::new(502)
                .insert_header("retry-after", "7")
                .set_body_json(json!({"errorMsg": "still failing"})),
        )
        .mount(&upstream)
        .await;

    let response = reqwest::Client::new()
        .post(format!("{base}/chat/completions"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": true,
            "messages": [{"role":"user","content":"Say OK"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 502);
    assert_eq!(
        response
            .headers()
            .get("retry-after")
            .and_then(|value| value.to_str().ok()),
        Some("7")
    );
    let request_id = response
        .headers()
        .get("x-request-id")
        .and_then(|value| value.to_str().ok())
        .unwrap()
        .to_string();
    let body: Value = response.json().await.unwrap();
    assert_eq!(body["request_id"], request_id);
    assert_eq!(body["error"]["retryable"], true);
    assert_eq!(chat_post_count(&upstream).await, 3);
    gateway.stop().await;
}

#[tokio::test]
async fn failed_chat_request_logs_one_terminal_failure() {
    let (upstream, gateway, base, logger) = start_gateway_with_logger().await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "errorMsg": "bad upstream request"
        })))
        .mount(&upstream)
        .await;

    let response = reqwest::Client::new()
        .post(format!("{base}/chat/completions"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": false,
            "messages": [{"role":"user","content":"failed private marker"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
    let _ = response.text().await.unwrap();

    let messages = request_log_messages(&logger);
    assert_eq!(messages.len(), 2);
    assert!(messages[1].starts_with(
        "gateway request failed; protocol=chat model=DeepSeek-V4.1-Flash-1017 stream=false status=400 result=failed elapsed="
    ));
    assert!(!messages[1].contains(" reason="));
    assert!(messages
        .iter()
        .all(|message| !message.contains("failed private marker")));
    gateway.stop().await;
}

#[tokio::test]
async fn rejected_chat_request_logs_failure_without_request_content() {
    let (_upstream, gateway, base, logger) = start_gateway_with_logger().await;
    let response = reqwest::Client::new()
        .post(format!("{base}/chat/completions"))
        .json(&json!({
            "model": "missing-model",
            "stream": false,
            "messages": [{"role":"user","content":"rejected private marker"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 404);
    let _ = response.text().await.unwrap();

    let messages = request_log_messages(&logger);
    assert_eq!(messages.len(), 1);
    assert!(messages[0].starts_with(
        "gateway request failed; protocol=chat model=missing-model stream=false result=failed elapsed="
    ));
    assert!(messages
        .iter()
        .all(|message| !message.contains("rejected private marker")));
    gateway.stop().await;
}

#[tokio::test]
async fn invalid_chat_json_logs_failure_without_request_body() {
    let (_upstream, gateway, base, logger) = start_gateway_with_logger().await;
    let response = reqwest::Client::new()
        .post(format!("{base}/chat/completions"))
        .header("content-type", "application/json")
        .body("{invalid-private-marker")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
    let _ = response.text().await.unwrap();

    let messages = request_log_messages(&logger);
    assert_eq!(messages.len(), 1);
    assert!(messages[0].starts_with("gateway request failed; protocol=chat result=failed elapsed="));
    assert!(messages
        .iter()
        .all(|message| !message.contains("invalid-private-marker")));
    gateway.stop().await;
}

#[tokio::test]
async fn chat_does_not_retry_non_retryable_statuses() {
    for status in [400u16, 404, 429] {
        let (upstream, gateway, base) = start_gateway().await;
        Mock::given(method("POST"))
            .and(path("/sse/codeGenie/maas/v2/chat/completions"))
            .respond_with(ResponseTemplate::new(status).set_body_json(json!({
                "errorMsg": "not retryable"
            })))
            .mount(&upstream)
            .await;

        let response = reqwest::Client::new()
            .post(format!("{base}/chat/completions"))
            .json(&json!({
                "model": "DeepSeek-V4.1-Flash-1017",
                "stream": true,
                "messages": [{"role":"user","content":"Say OK"}]
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status().as_u16(), status);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["retryable"], status == 429);
        assert!(body["request_id"].is_string());
        assert_eq!(chat_post_count(&upstream).await, 1);
        gateway.stop().await;
    }
}

async fn chat_post_count(upstream: &MockServer) -> usize {
    upstream
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|request| request.url.path() == "/sse/codeGenie/maas/v2/chat/completions")
        .count()
}

async fn wait_for_path_requests(upstream: &MockServer, path: &str) -> Vec<wiremock::Request> {
    for _ in 0..100 {
        let requests = upstream
            .received_requests()
            .await
            .unwrap()
            .into_iter()
            .filter(|request| request.url.path() == path)
            .collect::<Vec<_>>();
        if !requests.is_empty() {
            return requests;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("upstream did not receive a request for {path}");
}

#[tokio::test]
async fn chat_retries_transport_failure_before_sse_bytes() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_for_task = Arc::clone(&attempts);
    let upstream_task = tokio::spawn(async move {
        for attempt in 1..=2 {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buffer = vec![0u8; 8192];
            let _ = stream.read(&mut buffer).await;
            if attempt == 1 {
                drop(stream);
            } else {
                let body = "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"recovered\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(response.as_bytes()).await.unwrap();
            }
            attempts_for_task.fetch_add(1, Ordering::SeqCst);
        }
    });

    let temp = tempfile::tempdir().unwrap();
    let accounts = Arc::new(AccountService::with_store(AccountStore::new(
        temp.path().join("accounts.bin"),
    )));
    accounts
        .complete_login(LoginResult {
            user_id: "u-1".to_string(),
            user_name: "alice".to_string(),
            access_token: "upstream-access".to_string(),
            refresh_token: "upstream-refresh".to_string(),
            jwt_token: "header.payload.signature".to_string(),
            expires_at: i64::MAX,
            is_real_name: true,
        })
        .unwrap();
    let gateway = GatewayHandle::start(
        accounts,
        DevEcoClient::with_base_url(format!("http://127.0.0.1:{port}")),
        ModelCatalog::fallback(),
        GatewayConfig {
            port: 0,
            ..GatewayConfig::default()
        },
        Arc::new(Logger::new(20)),
    )
    .await
    .unwrap();

    let response = reqwest::Client::new()
        .post(format!(
            "http://127.0.0.1:{}/v1/chat/completions",
            gateway.port()
        ))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": true,
            "messages": [{"role":"user","content":"Say OK"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let text = response.text().await.unwrap();
    assert!(text.contains("recovered"));
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    upstream_task.await.unwrap();
    gateway.stop().await;
}

#[tokio::test]
async fn exit_session_queue_uses_completed_request_identity() {
    let (upstream, gateway, base) = start_gateway().await;
    mount_upstream_sse(&upstream, sse_text()).await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/exitSessionQueue"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&upstream)
        .await;

    let response = reqwest::Client::new()
        .post(format!("{base}/chat/completions"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": false,
            "messages": [{"role":"user","content":"release session"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let _ = response.text().await.unwrap();

    let chat_request = wait_for_path_requests(&upstream, "/sse/codeGenie/maas/v2/chat/completions")
        .await
        .remove(0);
    let exit_request = wait_for_path_requests(&upstream, "/sse/codeGenie/exitSessionQueue")
        .await
        .remove(0);
    assert_eq!(
        exit_request
            .url
            .query_pairs()
            .find(|(name, _)| name == "modelId")
            .map(|(_, value)| value.into_owned()),
        Some("DeepSeek-V4.1-Flash-1017".to_string())
    );
    for name in [
        "authorization",
        "session-id",
        "x-deveco-session",
        "chat-id",
        "x-deveco-task",
    ] {
        assert_eq!(
            chat_request.headers.get(name).unwrap(),
            exit_request.headers.get(name).unwrap(),
            "header mismatch: {name}"
        );
    }
    gateway.stop().await;
}

#[tokio::test]
async fn exit_session_queue_runs_after_upstream_failure() {
    let (upstream, gateway, base) = start_gateway().await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/maas/v2/chat/completions"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "errorMsg": "bad upstream request"
        })))
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path("/sse/codeGenie/exitSessionQueue"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&upstream)
        .await;

    let response = reqwest::Client::new()
        .post(format!("{base}/chat/completions"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": false,
            "messages": [{"role":"user","content":"fail and release"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
    let _ = response.text().await.unwrap();

    let exit_request = wait_for_path_requests(&upstream, "/sse/codeGenie/exitSessionQueue")
        .await
        .remove(0);
    assert!(exit_request.headers.contains_key("session-id"));
    gateway.stop().await;
}

#[tokio::test]
async fn client_disconnect_releases_session_queue() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (exit_tx, mut exit_rx) = tokio::sync::mpsc::channel::<String>(4);
    let server_task = tokio::spawn(async move {
        loop {
            let (mut stream, _) = match listener.accept().await {
                Ok(connection) => connection,
                Err(_) => break,
            };
            let exit_tx = exit_tx.clone();
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 16 * 1024];
                let read = stream.read(&mut buffer).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]);
                let request_line = request.lines().next().unwrap_or_default().to_string();
                if request_line.starts_with("POST /sse/codeGenie/exitSessionQueue") {
                    let _ = exit_tx.send(request_line).await;
                    let _ = stream
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        )
                        .await;
                    return;
                }
                let _ = stream
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: 1000000\r\nConnection: close\r\n\r\n",
                    )
                    .await;
                let _ = stream
                    .write_all(
                        b"data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"partial\"},\"finish_reason\":null}]}\n\n",
                    )
                    .await;
                let _ = stream.flush().await;
                tokio::time::sleep(std::time::Duration::from_secs(10)).await;
            });
        }
    });

    let (gateway, base, _logger, _trace_store, _temp) =
        start_gateway_with_trace_url(format!("http://127.0.0.1:{port}")).await;
    let mut response = reqwest::Client::new()
        .post(format!("{base}/chat/completions"))
        .json(&json!({
            "model": "DeepSeek-V4.1-Flash-1017",
            "stream": true,
            "messages": [{"role":"user","content":"disconnect"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert!(response.chunk().await.unwrap().is_some());
    drop(response);

    let request_line = tokio::time::timeout(std::time::Duration::from_secs(5), exit_rx.recv())
        .await
        .expect("timed out waiting for exitSessionQueue")
        .expect("exit request channel closed");
    assert!(request_line.starts_with("POST /sse/codeGenie/exitSessionQueue?modelId="));

    server_task.abort();
    gateway.stop().await;
}
