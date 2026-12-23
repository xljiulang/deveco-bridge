use base64::Engine;
use deveco_bridge::deveco_api::{
    DevEcoApiError, DevEcoClient, LoginCallback, ModelCatalog, QuotaSnapshot,
};
use serde_json::json;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[test]
fn login_callback_requires_matching_state_and_china_site() {
    let callback =
        LoginCallback::parse("code=state-123&tempToken=temp-secret&siteId=1", "state-123").unwrap();
    assert_eq!(callback.temp_token, "temp-secret");

    assert!(
        LoginCallback::parse("code=wrong&tempToken=temp-secret&siteId=1", "state-123").is_err()
    );
    assert!(
        LoginCallback::parse("code=state-123&tempToken=temp-secret&siteId=2", "state-123").is_err()
    );
}

#[test]
fn jwt_claims_extract_user_identity() {
    let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(r#"{"userId":"u-1","userName":"alice","exp":9000,"iat":1000}"#);
    let jwt = format!("header.{payload}.signature");

    let claims = deveco_bridge::deveco_api::parse_jwt_claims(&jwt).unwrap();
    assert_eq!(claims.user_id, "u-1");
    assert_eq!(claims.user_name, "alice");
}

#[test]
fn model_catalog_filters_blacklist_and_reads_capabilities() {
    let config = json!({
        "code": 200,
        "body": {
            "version": 19,
            "inner_models": [{
                "group_name": "mep",
                "group_name_cn": "Mep",
                "protocol": "openai",
                "model_configs": [
                    {
                        "model_id": "DeepSeek-V4.1-Flash-1017",
                        "thinking_mode": "on",
                        "context_window": 131072,
                        "output": "8192",
                        "input_modalities": "[\"text\",\"image\"]",
                        "tool_call_mode": "tool_calls",
                        "reasoning_effort": "{\"level\":[\"low\",\"high\"],\"default\":\"high\"}"
                    },
                    {
                        "model_id": "GLM-5.3",
                        "thinking_mode": "off",
                        "context_window": 65536,
                        "output": 4096,
                        "input_modalities": ["text"],
                        "tool_call_mode": "tool_calls"
                    },
                    {
                        "model_id": "Qwen3_5",
                        "context_window": 32768,
                        "tool_call_mode": "tool_calls"
                    }
                ],
                "task_default_model_map": {
                    "small_model": "DeepSeek-V4.1-Flash-1017",
                    "blacklist": "Qwen3_5"
                }
            }]
        }
    });

    let catalog = ModelCatalog::from_model_config(&config).unwrap();
    let ids: Vec<_> = catalog
        .models
        .iter()
        .map(|model| model.id.as_str())
        .collect();
    assert_eq!(ids, vec!["DeepSeek-V4.1-Flash-1017", "GLM-5.3"]);
    let deepseek = &catalog.models[0];
    assert_eq!(deepseek.context_window, 131072);
    assert_eq!(deepseek.max_output_tokens, 8192);
    assert!(deepseek.supports_tools);
    assert!(deepseek.supports_reasoning);
    assert_eq!(deepseek.input_modalities, vec!["text", "image"]);
}

#[test]
fn quota_snapshot_deduplicates_shared_model_pool() {
    let response = json!({
        "code": 200,
        "message": "success",
        "data": {
            "userMonthly": {"enabled": false},
            "userWeekly": {"enabled": false},
            "userHourly": {
                "enabled": true,
                "nextResetTime": "2026-12-16 00:00:00",
                "periodHours": 24,
                "usage": {
                    "Qwen": {"total": 500000000, "used": 303926, "remaining": 499696074},
                    "GLM-5.3": {"total": 500000000, "used": 303926, "remaining": 499696074}
                }
            }
        }
    });

    let quota = QuotaSnapshot::from_response(&response).unwrap();
    let hourly = quota.hourly.unwrap();
    assert_eq!(hourly.total, 500000000);
    assert_eq!(hourly.used, 303926);
    assert_eq!(hourly.remaining, 499696074);
    assert_eq!(hourly.period_hours, 24);
    assert!(quota.weekly.is_none());
    assert!(quota.monthly.is_none());
}

#[tokio::test]
async fn model_request_uses_bearer_and_compatibility_parameters() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/codeGenie/modelConfig"))
        .and(query_param("localVersion", "0"))
        .and(query_param("pluginVersion", "CLI.0.3.1-stable"))
        .and(header("authorization", "Bearer access-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "body": {
                "version": 19,
                "inner_models": [{
                    "group_name": "mep",
                    "protocol": "openai",
                    "model_configs": [{
                        "model_id": "DeepSeek-V4.1-Flash-1017",
                        "context_window": 131072,
                        "tool_call_mode": "tool_calls"
                    }]
                }]
            }
        })))
        .mount(&server)
        .await;

    let client = DevEcoClient::with_base_url(server.uri());
    let catalog = client.fetch_models("access-token", 0).await.unwrap();
    assert_eq!(catalog.models[0].id, "DeepSeek-V4.1-Flash-1017");
}

#[tokio::test]
async fn model_request_maps_invalid_token_envelope() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/codeGenie/modelConfig"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "errorCode": 5002,
            "errorMsg": "Request parameter error. authorization is null."
        })))
        .mount(&server)
        .await;

    let client = DevEcoClient::with_base_url(server.uri());
    let error = client.fetch_models("bad", 0).await.unwrap_err();
    assert!(matches!(error, DevEcoApiError::InvalidToken));
}

#[tokio::test]
async fn jwt_refresh_maps_forbidden_to_invalid_token() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/authrouter/auth/api/jwToken/check"))
        .and(header("jwtToken", "expired-jwt"))
        .and(header("refresh", "true"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;

    let client = DevEcoClient::with_base_url(server.uri());
    let error = client.refresh("expired-jwt").await.unwrap_err();
    assert!(matches!(error, DevEcoApiError::InvalidToken));
}

#[tokio::test]
async fn jwt_refresh_accepts_null_optional_fields() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/authrouter/auth/api/jwToken/check"))
        .and(header("jwtToken", "expired-jwt"))
        .and(header("refresh", "true"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": true,
            "userInfo": {
                "accessToken": "fresh-token",
                "refreshToken": null,
                "nationalCode": null,
                "realName": null
            }
        })))
        .mount(&server)
        .await;

    let client = DevEcoClient::with_base_url(server.uri());
    let refreshed = client.refresh("expired-jwt").await.unwrap();
    assert_eq!(refreshed.access_token, "fresh-token");
    assert!(refreshed.refresh_token.is_empty());
}

#[tokio::test]
async fn jwt_refresh_maps_null_access_token_to_invalid_token() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/authrouter/auth/api/jwToken/check"))
        .and(header("refresh", "true"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": true,
            "userInfo": {
                "accessToken": null,
                "refreshToken": "refresh",
                "nationalCode": "CN"
            }
        })))
        .mount(&server)
        .await;

    let client = DevEcoClient::with_base_url(server.uri());
    let error = client.refresh("expired-jwt").await.unwrap_err();
    assert!(matches!(error, DevEcoApiError::InvalidToken));
}

#[tokio::test]
async fn jwt_refresh_still_rejects_non_china_accounts() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/authrouter/auth/api/jwToken/check"))
        .and(header("refresh", "true"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": true,
            "userInfo": {
                "accessToken": "fresh-token",
                "refreshToken": "refresh",
                "nationalCode": "US"
            }
        })))
        .mount(&server)
        .await;

    let client = DevEcoClient::with_base_url(server.uri());
    let error = client.refresh("expired-jwt").await.unwrap_err();
    assert!(matches!(error, DevEcoApiError::Login(_)));
}
