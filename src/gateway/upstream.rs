use super::state::GatewayState;
use super::GatewayError;
use crate::deveco_api::{DevEcoApiError, CHAT_PATH};
use axum::body::Body;
use axum::http::{header, HeaderValue, Response};
use futures_util::StreamExt;
use rand::distributions::{Alphanumeric, DistString};
use serde_json::Value;

const STREAM_LIMIT: usize = 64 * 1024 * 1024;

pub struct UpstreamResponse {
    response: reqwest::Response,
    requested_model: String,
}

impl UpstreamResponse {
    pub fn passthrough(self) -> Response<Body> {
        let stream = self
            .response
            .bytes_stream()
            .map(|result| result.map_err(|error| std::io::Error::other(error.to_string())));
        let mut response = Response::new(Body::from_stream(stream));
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/event-stream; charset=utf-8"),
        );
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        response
    }

    pub fn into_inner(self) -> (reqwest::Response, String) {
        (self.response, self.requested_model)
    }
}

impl GatewayState {
    pub(super) async fn send_chat(
        &self,
        request: &Value,
        session: Option<&str>,
    ) -> Result<UpstreamResponse, GatewayError> {
        let mut token = self.ensure_token().await?;
        let model = request
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        for attempt in 0..2 {
            let response = self.send_chat_once(&token, request, session).await?;
            let status = response.status();
            let content_type = response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default()
                .to_string();
            if status.is_success()
                && content_type
                    .to_ascii_lowercase()
                    .starts_with("text/event-stream")
            {
                return Ok(UpstreamResponse {
                    response,
                    requested_model: model,
                });
            }
            let status_code = status.as_u16();
            let body = response.text().await.unwrap_or_default();
            let error = DevEcoApiError::from_response(status_code, &body);
            if matches!(error, DevEcoApiError::InvalidToken) && attempt == 0 {
                self.logger
                    .log("warn", "upstream token rejected; refreshing once");
                token = self.force_refresh_token().await?;
                continue;
            }
            if matches!(error, DevEcoApiError::Remote { status: 200, .. }) {
                self.logger.log(
                    "warn",
                    format!(
                        "upstream returned non-SSE response status={} content_type={}",
                        status_code, content_type
                    ),
                );
                return Err(GatewayError::InvalidUpstream(
                    "上游没有返回 text/event-stream".to_string(),
                ));
            }
            self.logger.log(
                "warn",
                format!(
                    "upstream request failed status={} content_type={}",
                    status_code, content_type
                ),
            );
            return Err(GatewayError::Api(error));
        }
        Err(GatewayError::Api(DevEcoApiError::InvalidToken))
    }

    async fn send_chat_once(
        &self,
        token: &str,
        request: &Value,
        session: Option<&str>,
    ) -> Result<reqwest::Response, GatewayError> {
        let chat_id = Alphanumeric.sample_string(&mut rand::thread_rng(), 32);
        let task_id = Alphanumeric.sample_string(&mut rand::thread_rng(), 32);
        let mut builder = self
            .client
            .http()
            .post(format!("{}{}", self.client.base_url(), CHAT_PATH))
            .bearer_auth(token)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "text/event-stream")
            .header("X-DevEco-Task", task_id)
            .header("Chat-Id", chat_id)
            .header("lang", "en")
            .json(request);
        if let Some(session) = session {
            builder = builder.header("Session-Id", session);
        }
        let response = builder
            .send()
            .await
            .map_err(|error| GatewayError::Api(DevEcoApiError::Network(error.to_string())))?;
        Ok(response)
    }

    pub(super) async fn aggregate(
        &self,
        upstream: UpstreamResponse,
        requested_model: &str,
    ) -> Result<Value, GatewayError> {
        let (response, _) = upstream.into_inner();
        let work = aggregate_response(response, requested_model.to_string());
        tokio::time::timeout(self.non_stream_timeout, work)
            .await
            .map_err(|_| GatewayError::Api(DevEcoApiError::Network("聚合响应超时".to_string())))?
    }
}

pub async fn aggregate_response(
    response: reqwest::Response,
    requested_model: String,
) -> Result<Value, GatewayError> {
    let mut chunks = response.bytes_stream();
    let mut buffer = Vec::new();
    let mut total = 0usize;
    let mut accumulator = openai_compat::chat::ChatCompletionAccumulator::default();
    while let Some(chunk) = chunks.next().await {
        let chunk =
            chunk.map_err(|error| GatewayError::Api(DevEcoApiError::Network(error.to_string())))?;
        total = total.saturating_add(chunk.len());
        if total > STREAM_LIMIT {
            return Err(GatewayError::InvalidUpstream(
                "聚合响应超过 64 MiB".to_string(),
            ));
        }
        buffer.extend_from_slice(&chunk);
        let mut consumed = 0;
        while let Some(relative) = buffer[consumed..].iter().position(|byte| *byte == b'\n') {
            let end = consumed + relative + 1;
            openai_compat::chat::process_sse_line(&mut accumulator, &buffer[consumed..end])
                .map_err(|error| {
                    GatewayError::InvalidUpstream(format!("{}: {}", error.code(), error.message()))
                })?;
            consumed = end;
            if accumulator.saw_done() {
                break;
            }
        }
        if consumed > 0 {
            buffer.drain(..consumed);
        }
        if accumulator.saw_done() {
            break;
        }
    }
    if !buffer.is_empty() && !accumulator.saw_done() {
        openai_compat::chat::process_sse_line(&mut accumulator, &buffer).map_err(|error| {
            GatewayError::InvalidUpstream(format!("{}: {}", error.code(), error.message()))
        })?;
    }
    accumulator.finish(&requested_model).map_err(|error| {
        GatewayError::InvalidUpstream(format!("{}: {}", error.code(), error.message()))
    })
}
