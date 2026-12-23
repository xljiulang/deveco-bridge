use crate::account::AccountError;
use crate::deveco_api::DevEcoApiError;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};

const REQUEST_ID_HEADER: &str = "x-request-id";

#[derive(Debug)]
pub enum GatewayError {
    Api(DevEcoApiError),
    Account(AccountError),
    InvalidRequest {
        code: &'static str,
        message: String,
    },
    Forbidden {
        code: &'static str,
        message: String,
    },
    ModelNotFound(String),
    InvalidUpstream(String),
    Internal(String),
    RetryAfter {
        source: Box<GatewayError>,
        retry_after: String,
    },
}

impl GatewayError {
    pub(super) fn with_retry_after(self, retry_after: Option<&HeaderValue>) -> Self {
        let Some(retry_after) = retry_after.and_then(|value| value.to_str().ok()) else {
            return self;
        };
        Self::RetryAfter {
            source: Box::new(self),
            retry_after: retry_after.to_string(),
        }
    }
}

impl From<DevEcoApiError> for GatewayError {
    fn from(error: DevEcoApiError) -> Self {
        Self::Api(error)
    }
}

impl From<AccountError> for GatewayError {
    fn from(error: AccountError) -> Self {
        Self::Account(error)
    }
}

impl IntoResponse for GatewayError {
    fn into_response(self) -> Response {
        if let Self::RetryAfter {
            source,
            retry_after,
        } = self
        {
            let mut response = source.into_response();
            if let Ok(value) = HeaderValue::from_str(&retry_after) {
                response.headers_mut().insert(header::RETRY_AFTER, value);
            }
            return response;
        }
        let (status, code, message, error_type) = match self {
            Self::Api(DevEcoApiError::InvalidToken) => (
                StatusCode::UNAUTHORIZED,
                "authentication_required",
                "请登录或重新登录华为账号".to_string(),
                "authentication_error",
            ),
            Self::Api(DevEcoApiError::InvalidModel(message)) => (
                StatusCode::NOT_FOUND,
                "model_not_found",
                message,
                "invalid_request_error",
            ),
            Self::Api(DevEcoApiError::RateLimited(message)) => (
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limit_exceeded",
                message,
                "rate_limit_error",
            ),
            Self::Api(DevEcoApiError::BadRequest(message)) => (
                StatusCode::BAD_REQUEST,
                "invalid_request",
                message,
                "invalid_request_error",
            ),
            Self::Api(error) => (
                StatusCode::BAD_GATEWAY,
                "upstream_error",
                error.to_string(),
                "upstream_error",
            ),
            Self::Account(AccountError::NoActiveAccount) => (
                StatusCode::UNAUTHORIZED,
                "authentication_required",
                "请先登录华为账号".to_string(),
                "authentication_error",
            ),
            Self::Account(AccountError::SessionExpired(_)) => (
                StatusCode::UNAUTHORIZED,
                "authentication_required",
                "华为登录已失效，请重新登录".to_string(),
                "authentication_error",
            ),
            Self::Account(error) => (
                StatusCode::BAD_GATEWAY,
                "account_error",
                error.to_string(),
                "authentication_error",
            ),
            Self::InvalidRequest { code, message } => (
                StatusCode::BAD_REQUEST,
                code,
                message,
                "invalid_request_error",
            ),
            Self::Forbidden { code, message } => {
                (StatusCode::FORBIDDEN, code, message, "permission_error")
            }
            Self::ModelNotFound(model) => (
                StatusCode::NOT_FOUND,
                "model_not_found",
                format!("The model '{model}' does not exist"),
                "invalid_request_error",
            ),
            Self::InvalidUpstream(message) => (
                StatusCode::BAD_GATEWAY,
                "upstream_invalid_response",
                message,
                "upstream_error",
            ),
            Self::Internal(message) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                message,
                "server_error",
            ),
            Self::RetryAfter { .. } => unreachable!("handled above"),
        };
        let retryable = is_retryable(code, status);
        let request_id = new_request_id();
        let mut response = (
            status,
            Json(json!({
                "error": {
                    "message": message,
                    "type": error_type,
                    "param": null,
                    "code": code,
                    "retryable": retryable
                },
                "request_id": request_id
            })),
        )
            .into_response();
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        if let Ok(value) = HeaderValue::from_str(&request_id) {
            response.headers_mut().insert(REQUEST_ID_HEADER, value);
        }
        response
    }
}

fn new_request_id() -> String {
    format!(
        "req_{:x}_{:x}",
        chrono::Utc::now().timestamp_millis(),
        next_request_sequence()
    )
}

fn next_request_sequence() -> u64 {
    static SEQUENCE: AtomicU64 = AtomicU64::new(1);
    SEQUENCE.fetch_add(1, Ordering::Relaxed)
}

fn is_retryable(code: &str, status: StatusCode) -> bool {
    match code {
        "authentication_required"
        | "origin_not_allowed"
        | "model_not_found"
        | "invalid_request"
        | "invalid_json"
        | "invalid_body"
        | "missing_model"
        | "invalid_request_error" => false,
        "rate_limit_exceeded" => true,
        _ if status.is_server_error() => true,
        _ => false,
    }
}
