use crate::account::AccountError;
use crate::deveco_api::DevEcoApiError;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

#[derive(Debug)]
pub enum GatewayError {
    Api(DevEcoApiError),
    Account(AccountError),
    InvalidRequest { code: &'static str, message: String },
    Forbidden { code: &'static str, message: String },
    ModelNotFound(String),
    InvalidUpstream(String),
    Internal(String),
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
        };
        let mut response = (
            status,
            Json(json!({
                "error": {
                    "message": message,
                    "type": error_type,
                    "param": null,
                    "code": code
                }
            })),
        )
            .into_response();
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        response
    }
}
