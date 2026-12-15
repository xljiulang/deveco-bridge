use std::fmt;

#[derive(Debug, Clone)]
pub enum DevEcoApiError {
    InvalidToken,
    InvalidModel(String),
    RateLimited(String),
    BadRequest(String),
    Remote { status: u16, message: String },
    Decode(String),
    Network(String),
    Login(String),
}

impl fmt::Display for DevEcoApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidToken => write!(f, "华为账号凭证无效或已过期"),
            Self::InvalidModel(message) => write!(f, "模型不可用: {message}"),
            Self::RateLimited(message) => write!(f, "请求过于频繁或额度不足: {message}"),
            Self::BadRequest(message) => write!(f, "请求参数错误: {message}"),
            Self::Remote { status, message } => write!(f, "上游返回 HTTP {status}: {message}"),
            Self::Decode(message) => write!(f, "解析上游响应失败: {message}"),
            Self::Network(message) => write!(f, "连接上游失败: {message}"),
            Self::Login(message) => write!(f, "华为登录失败: {message}"),
        }
    }
}

impl std::error::Error for DevEcoApiError {}

impl DevEcoApiError {
    pub fn from_response(status: u16, body: &str) -> Self {
        let lower = body.to_ascii_lowercase();
        let parsed = serde_json::from_str::<serde_json::Value>(body).ok();
        let code = parsed
            .as_ref()
            .and_then(|value| value.get("errorCode").or_else(|| value.get("code")))
            .and_then(|value| value.as_i64());
        let message = parsed
            .as_ref()
            .and_then(|value| {
                value
                    .get("errorMsg")
                    .or_else(|| value.get("message"))
                    .or_else(|| value.pointer("/error/message"))
            })
            .and_then(|value| value.as_str())
            .unwrap_or(body)
            .to_string();

        if status == 401
            || code == Some(4016)
            || code == Some(5002)
            || lower.contains("invalid access")
            || lower.contains("authorization is null")
        {
            return Self::InvalidToken;
        }
        if status == 404
            || lower.contains("invalidmodel")
            || lower.contains("model request failed")
            || lower.contains("retired")
        {
            return Self::InvalidModel(message);
        }
        if status == 429 || lower.contains("rate limit") || lower.contains("quota") {
            return Self::RateLimited(message);
        }
        if (400..500).contains(&status) {
            return Self::BadRequest(message);
        }
        Self::Remote { status, message }
    }
}
