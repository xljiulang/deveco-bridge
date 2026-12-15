use super::DevEcoApiError;
use base64::Engine;
use rand::distributions::{Alphanumeric, DistString};
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::form_urlencoded;

pub const AUTH_APPLY_PATH: &str = "/console/DevEcoIDE/apply";
pub const DEFAULT_APP_ID: &str = "1008";
pub const AUTH_VERSION: &str = "1.0.0";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginCallback {
    pub temp_token: String,
    pub site_id: String,
}

impl LoginCallback {
    pub fn parse(raw_query: &str, expected_state: &str) -> Result<Self, DevEcoApiError> {
        let query = raw_query.strip_prefix('?').unwrap_or(raw_query);
        let mut code = None;
        let mut temp_token = None;
        let mut site_id = None;
        let mut quit = None;
        for (key, value) in form_urlencoded::parse(query.as_bytes()) {
            match key.as_ref() {
                "code" => code = Some(value.into_owned()),
                "tempToken" => temp_token = Some(value.into_owned()),
                "siteId" => site_id = Some(value.into_owned()),
                "quit" => quit = Some(value.into_owned()),
                _ => {}
            }
        }
        if quit
            .as_deref()
            .is_some_and(|value| value == "true" || value == "access_denied")
        {
            return Err(DevEcoApiError::Login("用户取消了登录".to_string()));
        }
        if code.as_deref() != Some(expected_state) {
            return Err(DevEcoApiError::Login("登录回调 state 不匹配".to_string()));
        }
        if site_id.as_deref() != Some("1") {
            return Err(DevEcoApiError::Login("仅支持中国区华为账号".to_string()));
        }
        let temp_token = temp_token
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| DevEcoApiError::Login("登录回调缺少 tempToken".to_string()))?;
        Ok(Self {
            temp_token,
            site_id: "1".to_string(),
        })
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct JwtClaims {
    #[serde(rename = "userId")]
    pub user_id: String,
    #[serde(rename = "userName")]
    pub user_name: String,
    #[serde(default)]
    pub exp: i64,
    #[serde(default)]
    pub iat: i64,
}

pub fn parse_jwt_claims(jwt: &str) -> Result<JwtClaims, DevEcoApiError> {
    let payload = jwt
        .split('.')
        .nth(1)
        .ok_or_else(|| DevEcoApiError::Login("JWT 格式无效".to_string()))?;
    let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload)
        .map_err(|error| DevEcoApiError::Login(format!("JWT 解码失败: {error}")))?;
    serde_json::from_slice(&decoded)
        .map_err(|error| DevEcoApiError::Login(format!("JWT 内容无效: {error}")))
}

pub struct LoginSession {
    state: String,
    port: u16,
    listener: TcpListener,
    base_url: String,
    app_id: String,
}

impl LoginSession {
    pub async fn bind(base_url: impl Into<String>) -> Result<Self, DevEcoApiError> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|error| DevEcoApiError::Login(format!("绑定登录回调端口失败: {error}")))?;
        let port = listener
            .local_addr()
            .map_err(|error| DevEcoApiError::Login(format!("读取登录回调端口失败: {error}")))?
            .port();
        Ok(Self {
            state: Alphanumeric.sample_string(&mut rand::thread_rng(), 32),
            port,
            listener,
            base_url: base_url.into().trim_end_matches('/').to_string(),
            app_id: DEFAULT_APP_ID.to_string(),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn login_url(&self) -> String {
        format!(
            "{}{}?port={}&appid={}&code={}",
            self.base_url, AUTH_APPLY_PATH, self.port, self.app_id, self.state
        )
    }

    pub async fn wait_for_callback(self) -> Result<LoginCallback, DevEcoApiError> {
        let (mut stream, _) = self
            .listener
            .accept()
            .await
            .map_err(|error| DevEcoApiError::Login(format!("等待登录回调失败: {error}")))?;
        let mut buffer = vec![0u8; 16384];
        let length = stream
            .read(&mut buffer)
            .await
            .map_err(|error| DevEcoApiError::Login(format!("读取登录回调失败: {error}")))?;
        let request = String::from_utf8_lossy(&buffer[..length]);
        let target = request
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .ok_or_else(|| DevEcoApiError::Login("登录回调请求无效".to_string()))?;
        let query = target.split_once('?').map_or("", |(_, query)| query);
        let result = LoginCallback::parse(query, &self.state);
        let location = if result.is_ok() {
            format!("{}/console/DevEcoCode/loginSuccess", self.base_url)
        } else {
            format!("{}/console/DevEcoCode/loginFailed", self.base_url)
        };
        let response = format!(
            "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let _ = stream.write_all(response.as_bytes()).await;
        result
    }
}
