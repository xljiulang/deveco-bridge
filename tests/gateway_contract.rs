use deveco_bridge::account::{AccountService, AccountState, AccountStore, LoginResult};
use deveco_bridge::deveco_api::{DevEcoClient, ModelCatalog};
use deveco_bridge::gateway::{GatewayConfig, GatewayHandle};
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
        .and(header("session-id", "session-1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(sse_text().into_bytes(), "text/event-stream"),
        )
        .mount(&upstream)
        .await;

    let response = reqwest::Client::new()
        .post(format!("{base}/chat/completions"))
        .header("x-deveco-session", "session-1")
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
        .header("x-deveco-session", "private-session-marker")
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
async fn trace_all_policy_records_redacted_gateway_exchange() {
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
    assert!(!text.contains("upstream-secret"));
    assert!(!text.contains("client-secret"));
    assert!(!text.contains("cookie-secret"));
    assert!(text.contains("OK"));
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
