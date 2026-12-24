use super::error::DevEcoApiError;
use super::login::{parse_jwt_claims, AUTH_VERSION, DEFAULT_APP_ID};
use super::models::ModelCatalog;
use super::quota::QuotaSnapshot;
use crate::account::{LoginResult, RefreshResult, ACCESS_TOKEN_TTL_MS};
use rand::distributions::{Alphanumeric, DistString};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, COOKIE};
use serde_json::Value;
use std::path::Path;

pub const DEFAULT_BASE_URL: &str = "https://cn.devecostudio.huawei.com";
pub const PLUGIN_VERSION: &str = "0.3.1-stable";
pub const CHAT_PATH: &str = "/sse/codeGenie/maas/v2/chat/completions";
pub const MODEL_CONFIG_PATH: &str = "/codeGenie/modelConfig";
pub const QUOTA_PATH: &str = "/sse/codeGenie/queryUsageQuota";
pub const EXIT_SESSION_QUEUE_PATH: &str = "/sse/codeGenie/exitSessionQueue";

#[derive(Clone)]
pub struct DevEcoClient {
    base_url: String,
    http: reqwest::Client,
}

impl DevEcoClient {
    pub fn new() -> Self {
        Self::with_base_url(DEFAULT_BASE_URL)
    }

    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            http: reqwest::Client::builder()
                .user_agent(concat!("DevEco-Bridge/", env!("CARGO_PKG_VERSION")))
                .build()
                .expect("static HTTP client configuration is valid"),
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    pub async fn login_from_temp_token(
        &self,
        temp_token: &str,
    ) -> Result<LoginResult, DevEcoApiError> {
        let response = self
            .http
            .get(format!(
                "{}/authrouter/auth/api/temptoken/check",
                self.base_url
            ))
            .query(&[
                (
                    "tempToken",
                    temp_token.split('&').next().unwrap_or(temp_token),
                ),
                ("site", "CN"),
                ("version", AUTH_VERSION),
                ("appid", DEFAULT_APP_ID),
            ])
            .send()
            .await
            .map_err(network)?;
        let status = response.status().as_u16();
        let jwt = response.text().await.map_err(network)?;
        if status != 200 {
            return Err(DevEcoApiError::from_response(status, &jwt));
        }
        let jwt = jwt.trim().to_string();
        let info = self.user_info(&jwt, false).await?;
        let claims = parse_jwt_claims(&jwt)?;
        Ok(LoginResult {
            user_id: claims.user_id,
            user_name: claims.user_name,
            access_token: info.access_token,
            refresh_token: info.refresh_token,
            jwt_token: jwt,
            expires_at: chrono::Utc::now().timestamp_millis() + ACCESS_TOKEN_TTL_MS,
            is_real_name: info.is_real_name,
        })
    }

    pub async fn refresh(&self, jwt: &str) -> Result<RefreshResult, DevEcoApiError> {
        let info = self.user_info(jwt, true).await?;
        Ok(RefreshResult {
            access_token: info.access_token,
            refresh_token: info.refresh_token,
            expires_at: chrono::Utc::now().timestamp_millis() + ACCESS_TOKEN_TTL_MS,
            is_real_name: info.is_real_name,
        })
    }

    async fn user_info(&self, jwt: &str, refresh: bool) -> Result<UserInfo, DevEcoApiError> {
        let response = self
            .http
            .get(format!(
                "{}/authrouter/auth/api/jwToken/check",
                self.base_url
            ))
            .header("jwtToken", jwt)
            .header("refresh", if refresh { "true" } else { "false" })
            .send()
            .await
            .map_err(network)?;
        let status = response.status().as_u16();
        let text = response.text().await.map_err(network)?;
        if status == 401 || status == 403 {
            return Err(DevEcoApiError::InvalidToken);
        }
        if status != 200 {
            return Err(DevEcoApiError::from_response(status, &text));
        }
        let envelope: JwtEnvelope = serde_json::from_str(&text)
            .map_err(|error| DevEcoApiError::Decode(error.to_string()))?;
        if !envelope.status {
            return Err(DevEcoApiError::InvalidToken);
        }
        let info = envelope
            .user_info
            .ok_or_else(|| DevEcoApiError::Decode("校验响应缺少 userInfo".to_string()))?;
        if info.access_token.trim().is_empty() {
            return if refresh {
                Err(DevEcoApiError::InvalidToken)
            } else {
                Err(DevEcoApiError::Decode(
                    "校验响应缺少 accessToken".to_string(),
                ))
            };
        }
        let national_code = info.national_code.trim();
        if !national_code.is_empty() && !national_code.eq_ignore_ascii_case("CN") {
            return Err(DevEcoApiError::Login("仅支持中国区华为账号".to_string()));
        }
        if national_code.is_empty() && !refresh {
            return Err(DevEcoApiError::Decode(
                "校验响应缺少 nationalCode".to_string(),
            ));
        }
        Ok(info)
    }

    pub async fn fetch_models(
        &self,
        access_token: &str,
        local_version: i64,
    ) -> Result<ModelCatalog, DevEcoApiError> {
        let url = format!("{}{}", self.base_url, MODEL_CONFIG_PATH);
        let plugin_version = format!("CLI.{PLUGIN_VERSION}");
        let response = crate::net::send_idempotent(|| {
            self.http
                .get(&url)
                .bearer_auth(access_token)
                .query(&[
                    ("localVersion", local_version.to_string()),
                    ("pluginVersion", plugin_version.clone()),
                ])
                .send()
        })
        .await
        .map_err(network)?;
        let status = response.status.as_u16();
        let text = response.text;
        if status != 200 {
            return Err(DevEcoApiError::from_response(status, &text));
        }
        let value: Value = serde_json::from_str(&text)
            .map_err(|error| DevEcoApiError::Decode(error.to_string()))?;
        if value.get("errorCode").is_some() {
            return Err(DevEcoApiError::from_response(200, &text));
        }
        ModelCatalog::from_model_config(&value)
    }

    pub async fn fetch_models_or_cache(
        &self,
        access_token: &str,
        local_version: i64,
        cache_path: &Path,
    ) -> Result<ModelCatalog, DevEcoApiError> {
        match self.fetch_models(access_token, local_version).await {
            Ok(catalog) => {
                let _ = catalog.save_cache(cache_path);
                Ok(catalog)
            }
            Err(error) => {
                if let Some(cache) = ModelCatalog::load_cache(cache_path) {
                    Ok(cache)
                } else if matches!(
                    error,
                    DevEcoApiError::Network(_) | DevEcoApiError::Decode(_)
                ) {
                    Ok(ModelCatalog::fallback())
                } else {
                    Err(error)
                }
            }
        }
    }

    pub async fn fetch_quota(&self, access_token: &str) -> Result<QuotaSnapshot, DevEcoApiError> {
        let chat_id = Alphanumeric.sample_string(&mut rand::thread_rng(), 32);
        let url = format!("{}{}", self.base_url, QUOTA_PATH);
        let response = crate::net::send_idempotent(|| {
            self.http
                .post(&url)
                .bearer_auth(access_token)
                .header(CONTENT_TYPE, "application/json")
                .header("Chat-Id", &chat_id)
                .header("lang", "en")
                .body("{}")
                .send()
        })
        .await
        .map_err(network)?;
        let status = response.status.as_u16();
        let text = response.text;
        if status != 200 {
            return Err(DevEcoApiError::from_response(status, &text));
        }
        let value: Value = serde_json::from_str(&text)
            .map_err(|error| DevEcoApiError::Decode(error.to_string()))?;
        QuotaSnapshot::from_response(&value)
    }

    pub async fn exit_session_queue(
        &self,
        access_token: &str,
        model: &str,
        session_id: &str,
        chat_id: &str,
        task_id: &str,
    ) -> Result<(), DevEcoApiError> {
        let response = self
            .http
            .post(format!("{}{}", self.base_url, EXIT_SESSION_QUEUE_PATH))
            .query(&[("modelId", model)])
            .bearer_auth(access_token)
            .header(CONTENT_TYPE, "application/json")
            .header("Session-Id", session_id)
            .header("x-deveco-session", session_id)
            .header("x-deveco-task", task_id)
            .header("Chat-Id", chat_id)
            .send()
            .await
            .map_err(network)?;
        let status = response.status().as_u16();
        if (200..300).contains(&status) {
            return Ok(());
        }
        let body = response.text().await.unwrap_or_default();
        Err(DevEcoApiError::from_response(status, &body))
    }
}

impl Default for DevEcoClient {
    fn default() -> Self {
        Self::new()
    }
}

pub fn sanitize_forward_headers(headers: &mut reqwest::header::HeaderMap) {
    headers.remove(AUTHORIZATION);
    headers.remove(COOKIE);
}

#[derive(Debug, Clone)]
pub struct UserInfo {
    pub access_token: String,
    pub refresh_token: String,
    pub national_code: String,
    pub is_real_name: bool,
}

#[derive(serde::Deserialize)]
struct JwtEnvelope {
    status: bool,
    #[serde(rename = "userInfo")]
    user_info: Option<UserInfo>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct UserInfoWire {
    access_token: Option<String>,
    refresh_token: Option<String>,
    national_code: Option<String>,
    real_name: Option<Value>,
}

impl<'de> serde::Deserialize<'de> for UserInfo {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let wire = UserInfoWire::deserialize(deserializer)?;
        Ok(Self {
            access_token: wire.access_token.unwrap_or_default(),
            refresh_token: wire.refresh_token.unwrap_or_default(),
            national_code: wire.national_code.unwrap_or_default(),
            is_real_name: match wire.real_name {
                Some(Value::Bool(value)) => value,
                Some(Value::String(value)) => value.eq_ignore_ascii_case("true"),
                _ => false,
            },
        })
    }
}

fn network(error: reqwest::Error) -> DevEcoApiError {
    DevEcoApiError::Network(crate::net::format_error_chain(&error))
}
