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
pub const DEFAULT_LOGIN_PORTS: [u16; 5] = [10101, 34567, 34568, 34569, 34570];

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
            .is_some_and(|value| value == "true" || value == "quit" || value == "access_denied")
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
        Self::bind_with_ports(base_url, DEFAULT_LOGIN_PORTS).await
    }

    pub async fn bind_with_ports(
        base_url: impl Into<String>,
        ports: impl IntoIterator<Item = u16>,
    ) -> Result<Self, DevEcoApiError> {
        let mut listener = None;
        let mut last_error = None;
        for port in ports {
            match TcpListener::bind(("127.0.0.1", port)).await {
                Ok(bound) => {
                    listener = Some(bound);
                    break;
                }
                Err(error) => last_error = Some(error),
            }
        }
        let listener = listener.ok_or_else(|| {
            DevEcoApiError::Login(format!(
                "登录回调端口均被占用: {}",
                last_error
                    .map(|error| error.to_string())
                    .unwrap_or_else(|| "没有可用端口".to_string())
            ))
        })?;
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
        loop {
            let (mut stream, _) = self
                .listener
                .accept()
                .await
                .map_err(|error| DevEcoApiError::Login(format!("等待登录回调失败: {error}")))?;
            let request = match read_request(&mut stream).await {
                Ok(request) => request,
                Err(_) => {
                    write_response(&mut stream, "400 Bad Request", None, b"Bad Request").await;
                    continue;
                }
            };
            let mut request_line = request.first_line.split_whitespace();
            let Some(method) = request_line.next() else {
                write_response(&mut stream, "400 Bad Request", None, b"Bad Request").await;
                continue;
            };
            let Some(target) = request_line.next() else {
                write_response(&mut stream, "400 Bad Request", None, b"Bad Request").await;
                continue;
            };
            let (path, query) = target.split_once('?').unwrap_or((target, ""));
            if path != "/callback" {
                write_response(&mut stream, "404 Not Found", None, b"Not Found").await;
                continue;
            }

            let form = if method.eq_ignore_ascii_case("POST") && !request.body.is_empty() {
                String::from_utf8_lossy(&request.body).into_owned()
            } else {
                query.to_string()
            };
            if !has_field(&form, "code") {
                write_response(&mut stream, "400 Bad Request", None, b"Missing code").await;
                continue;
            }
            match LoginCallback::parse(&form, &self.state) {
                Ok(callback) => {
                    let location = format!("{}/console/DevEcoCode/loginSuccess", self.base_url);
                    write_response(&mut stream, "302 Found", Some(&location), b"").await;
                    return Ok(callback);
                }
                Err(error) if error.to_string().contains("state 不匹配") => {
                    write_response(&mut stream, "400 Bad Request", None, b"Invalid state").await;
                }
                Err(error) => {
                    let location = format!("{}/console/DevEcoCode/loginFailed", self.base_url);
                    write_response(&mut stream, "302 Found", Some(&location), b"").await;
                    return Err(error);
                }
            }
        }
    }
}

struct HttpRequest {
    first_line: String,
    body: Vec<u8>,
}

async fn read_request(stream: &mut tokio::net::TcpStream) -> Result<HttpRequest, DevEcoApiError> {
    const MAX_REQUEST_BYTES: usize = 64 * 1024;
    let mut bytes = Vec::with_capacity(4096);
    let header_end = loop {
        if let Some(position) = find_header_end(&bytes) {
            break position;
        }
        if bytes.len() >= MAX_REQUEST_BYTES {
            return Err(DevEcoApiError::Login(
                "登录回调请求超过大小限制".to_string(),
            ));
        }
        let mut chunk = [0u8; 2048];
        let length = stream
            .read(&mut chunk)
            .await
            .map_err(|error| DevEcoApiError::Login(format!("读取登录回调失败: {error}")))?;
        if length == 0 {
            return Err(DevEcoApiError::Login("登录回调连接提前关闭".to_string()));
        }
        bytes.extend_from_slice(&chunk[..length]);
    };
    let header_bytes = &bytes[..header_end];
    let header_text = String::from_utf8_lossy(header_bytes);
    let first_line = header_text
        .lines()
        .next()
        .unwrap_or_default()
        .trim()
        .to_string();
    let content_length = header_text
        .lines()
        .skip(1)
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.trim()
                .eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().ok())
                .flatten()
        })
        .unwrap_or(0)
        .min(MAX_REQUEST_BYTES);
    let mut body = bytes[header_end + 4..].to_vec();
    while body.len() < content_length {
        let mut chunk = [0u8; 2048];
        let length = stream
            .read(&mut chunk)
            .await
            .map_err(|error| DevEcoApiError::Login(format!("读取登录表单失败: {error}")))?;
        if length == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..length]);
    }
    body.truncate(content_length);
    Ok(HttpRequest { first_line, body })
}

fn find_header_end(bytes: &[u8]) -> Option<usize> {
    bytes.windows(4).position(|window| window == b"\r\n\r\n")
}

fn has_field(form: &str, name: &str) -> bool {
    form_urlencoded::parse(form.as_bytes()).any(|(key, _)| key == name)
}

async fn write_response(
    stream: &mut tokio::net::TcpStream,
    status: &str,
    location: Option<&str>,
    body: &[u8],
) {
    let mut response = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    if let Some(location) = location {
        response.push_str(&format!("Location: {location}\r\n"));
    }
    response.push_str("\r\n");
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.write_all(body).await;
}
