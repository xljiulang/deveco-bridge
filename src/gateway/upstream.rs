use super::request_log::RequestLog;
use super::state::GatewayState;
use super::GatewayError;
use crate::deveco_api::{DevEcoApiError, CHAT_PATH};
use crate::http_trace::{HttpTraceRecord, HttpTraceStore};
use crate::settings::HttpLogFilter;
use axum::body::Body;
use axum::http::{header, HeaderValue, Response};
use futures_util::StreamExt;
use rand::distributions::{Alphanumeric, DistString};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const STREAM_LIMIT: usize = 64 * 1024 * 1024;
const TRACE_ABNORMAL_HEAD_BYTES: usize = 4 * 1024 * 1024;
const TRACE_ABNORMAL_TAIL_BYTES: usize = 4 * 1024 * 1024;
const TRACE_TRUNCATION_MARKER: &[u8] = b"\r\n\r\n[trace truncated]\r\n\r\n";
const UPSTREAM_MAX_ATTEMPTS: usize = 3;
const UPSTREAM_RETRY_DELAYS: [Duration; UPSTREAM_MAX_ATTEMPTS - 1] =
    [Duration::from_millis(500), Duration::from_secs(1)];

pub struct UpstreamResponse {
    response: reqwest::Response,
    requested_model: String,
    trace: Option<TraceCollector>,
}

impl UpstreamResponse {
    pub fn passthrough(self) -> Response<Body> {
        struct StreamState {
            source: std::pin::Pin<
                Box<dyn futures_util::Stream<Item = Result<bytes::Bytes, reqwest::Error>> + Send>,
            >,
            trace: Option<TraceCollector>,
            done: bool,
        }
        let state = StreamState {
            source: Box::pin(self.response.bytes_stream()),
            trace: self.trace,
            done: false,
        };
        let stream = futures_util::stream::unfold(state, |mut state| async move {
            if state.done {
                return None;
            }
            match state.source.next().await {
                Some(Ok(chunk)) => {
                    if let Some(trace) = state.trace.as_mut() {
                        trace.append(&chunk);
                    }
                    Some((Ok(chunk), state))
                }
                Some(Err(error)) => {
                    if let Some(mut trace) = state.trace.take() {
                        trace.finish("stream_error");
                    }
                    state.done = true;
                    Some((Err(std::io::Error::other(error.to_string())), state))
                }
                None => {
                    if let Some(mut trace) = state.trace.take() {
                        trace.finish("completed");
                    }
                    None
                }
            }
        });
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

    pub fn into_inner(self) -> (reqwest::Response, String, Option<TraceCollector>) {
        (self.response, self.requested_model, self.trace)
    }
}

impl GatewayState {
    pub(super) async fn send_chat(
        &self,
        request: &Value,
        session: Option<&str>,
        protocol: &str,
        mut request_log: RequestLog,
    ) -> Result<UpstreamResponse, GatewayError> {
        let mut issued = self.ensure_token().await?;
        let model = request
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let request_body = serde_json::to_vec(request).unwrap_or_default();
        for attempt in 0..2 {
            let response = self
                .send_chat_with_retries(&issued.token, request, session)
                .await?;
            let status = response.status();
            let retry_after = response.headers().get(header::RETRY_AFTER).cloned();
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
                let trace = self.trace_collector(
                    protocol,
                    status.as_u16(),
                    &request_body,
                    response.headers(),
                    Some(request_log),
                );
                return Ok(UpstreamResponse {
                    response,
                    requested_model: model,
                    trace: Some(trace),
                });
            }
            let status_code = status.as_u16();
            let body = response.text().await.unwrap_or_default();
            let error = DevEcoApiError::from_response(status_code, &body);
            if matches!(error, DevEcoApiError::InvalidToken) && attempt == 0 {
                self.logger
                    .log("warn", "upstream token rejected; refreshing once");
                issued = self.force_refresh_token(&issued.user_name).await?;
                continue;
            }
            if matches!(error, DevEcoApiError::InvalidToken) {
                self.account.mark_expired_if_current(
                    &issued.user_name,
                    issued.revision,
                    "华为登录已失效，请重新登录",
                );
                self.logger
                    .log("warn", "华为登录已失效：刷新后的访问令牌仍被上游拒绝");
            }
            self.record_failed_trace(
                protocol,
                &request_body,
                status_code,
                &content_type,
                &body,
                request_log,
            );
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
                )
                .with_retry_after(retry_after.as_ref()));
            }
            self.logger.log(
                "warn",
                format!(
                    "upstream request failed status={} content_type={}",
                    status_code, content_type
                ),
            );
            return Err(GatewayError::Api(error).with_retry_after(retry_after.as_ref()));
        }
        request_log.finish(None, "failed");
        Err(GatewayError::Api(DevEcoApiError::InvalidToken))
    }

    async fn send_chat_with_retries(
        &self,
        token: &str,
        request: &Value,
        session: Option<&str>,
    ) -> Result<reqwest::Response, GatewayError> {
        let mut retry_index = 0usize;
        let mut transport_retry_used = false;
        for attempt in 1..=UPSTREAM_MAX_ATTEMPTS {
            match self.send_chat_once(token, request, session).await {
                Ok(response) => {
                    if is_retryable_upstream_status(response.status())
                        && attempt < UPSTREAM_MAX_ATTEMPTS
                    {
                        let delay = upstream_retry_delay(retry_index);
                        retry_index += 1;
                        self.logger.log(
                            "warn",
                            format!(
                                "gateway.upstream_retry attempt={attempt}/{UPSTREAM_MAX_ATTEMPTS} status={} delay_ms={}",
                                response.status().as_u16(),
                                delay.as_millis()
                            ),
                        );
                        drop(response);
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    return Ok(response);
                }
                Err(error) => {
                    let detail = error.to_string();
                    if !transport_retry_used && attempt < UPSTREAM_MAX_ATTEMPTS {
                        transport_retry_used = true;
                        let delay = upstream_retry_delay(retry_index);
                        retry_index += 1;
                        self.logger.log(
                            "warn",
                            format!(
                                "gateway.upstream_transport_retry attempt={attempt}/{UPSTREAM_MAX_ATTEMPTS} error={detail} delay_ms={}",
                                delay.as_millis()
                            ),
                        );
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    return Err(GatewayError::Api(DevEcoApiError::Network(detail)));
                }
            }
        }
        Err(GatewayError::Api(DevEcoApiError::Network(
            "连接上游失败".to_string(),
        )))
    }

    async fn send_chat_once(
        &self,
        token: &str,
        request: &Value,
        session: Option<&str>,
    ) -> Result<reqwest::Response, reqwest::Error> {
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
        builder.send().await
    }

    pub(super) async fn aggregate(
        &self,
        upstream: UpstreamResponse,
        requested_model: &str,
    ) -> Result<Value, GatewayError> {
        let (response, _, trace) = upstream.into_inner();
        aggregate_response(
            response,
            requested_model.to_string(),
            trace,
            self.non_stream_timeout,
        )
        .await
    }

    fn trace_collector(
        &self,
        protocol: &str,
        status: u16,
        request_body: &[u8],
        response_headers: &reqwest::header::HeaderMap,
        request_log: Option<RequestLog>,
    ) -> TraceCollector {
        let request_headers = BTreeMap::from([
            ("content-type".to_string(), "application/json".to_string()),
            ("authorization".to_string(), "Bearer [REDACTED]".to_string()),
        ]);
        TraceCollector {
            store: self.trace_store.clone(),
            policy: self.trace_policy.load(Ordering::SeqCst) == 1,
            record: HttpTraceRecord {
                id: Alphanumeric.sample_string(&mut rand::thread_rng(), 24),
                started_at: chrono::Local::now().to_rfc3339(),
                method: "POST".to_string(),
                path: if protocol == "responses" {
                    "/v1/responses".to_string()
                } else {
                    "/v1/chat/completions".to_string()
                },
                protocol: protocol.to_string(),
                stream: true,
                elapsed_ms: 0,
                status,
                result: "in_progress".to_string(),
                request_headers,
                request_body: request_body.to_vec(),
                request_truncated: request_body.len() > STREAM_LIMIT,
                response_headers: header_map_to_btree(response_headers),
                response_body: Vec::new(),
                response_truncated: false,
            },
            started: Instant::now(),
            recorded: false,
            head: Vec::new(),
            tail: VecDeque::new(),
            response_total: 0,
            truncated: false,
            request_log,
        }
    }

    fn record_failed_trace(
        &self,
        protocol: &str,
        request_body: &[u8],
        status: u16,
        content_type: &str,
        body: &str,
        request_log: RequestLog,
    ) {
        let mut headers = reqwest::header::HeaderMap::new();
        if let Ok(value) = reqwest::header::HeaderValue::from_str(content_type) {
            headers.insert(reqwest::header::CONTENT_TYPE, value);
        }
        let mut trace =
            self.trace_collector(protocol, status, request_body, &headers, Some(request_log));
        trace.append(body.as_bytes());
        trace.finish("failed");
    }
}

pub async fn aggregate_response(
    response: reqwest::Response,
    requested_model: String,
    mut trace: Option<TraceCollector>,
    timeout: Duration,
) -> Result<Value, GatewayError> {
    let mut chunks = response.bytes_stream();
    let mut buffer = Vec::new();
    let mut total = 0usize;
    let mut accumulator = openai_compat::chat::ChatCompletionAccumulator::default();
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let next = tokio::time::timeout_at(deadline, chunks.next())
            .await
            .map_err(|_| {
                if let Some(trace) = trace.as_mut() {
                    trace.finish("failed");
                }
                GatewayError::Api(DevEcoApiError::Network("聚合响应超时".to_string()))
            })?;
        let Some(chunk) = next else {
            break;
        };
        let chunk = match chunk {
            Ok(chunk) => chunk,
            Err(error) => {
                if let Some(trace) = trace.as_mut() {
                    trace.finish("stream_error");
                }
                return Err(GatewayError::Api(DevEcoApiError::Network(
                    error.to_string(),
                )));
            }
        };
        if let Some(trace) = trace.as_mut() {
            trace.append(&chunk);
        }
        total = total.saturating_add(chunk.len());
        if total > STREAM_LIMIT {
            if let Some(trace) = trace.as_mut() {
                trace.finish("failed");
            }
            return Err(GatewayError::InvalidUpstream(
                "聚合响应超过 64 MiB".to_string(),
            ));
        }
        buffer.extend_from_slice(&chunk);
        let mut consumed = 0;
        while let Some(relative) = buffer[consumed..].iter().position(|byte| *byte == b'\n') {
            let end = consumed + relative + 1;
            if let Err(error) =
                openai_compat::chat::process_sse_line(&mut accumulator, &buffer[consumed..end])
            {
                if let Some(trace) = trace.as_mut() {
                    trace.finish("failed");
                }
                return Err(GatewayError::InvalidUpstream(format!(
                    "{}: {}",
                    error.code(),
                    error.message()
                )));
            }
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
        if let Err(error) = openai_compat::chat::process_sse_line(&mut accumulator, &buffer) {
            if let Some(trace) = trace.as_mut() {
                trace.finish("failed");
            }
            return Err(GatewayError::InvalidUpstream(format!(
                "{}: {}",
                error.code(),
                error.message()
            )));
        }
    }
    match accumulator.finish(&requested_model) {
        Ok(value) => {
            if let Some(mut trace) = trace.take() {
                trace.finish("completed");
            }
            Ok(value)
        }
        Err(error) => {
            if let Some(trace) = trace.as_mut() {
                trace.finish("failed");
            }
            Err(GatewayError::InvalidUpstream(format!(
                "{}: {}",
                error.code(),
                error.message()
            )))
        }
    }
}

pub struct TraceCollector {
    store: HttpTraceStore,
    policy: bool,
    record: HttpTraceRecord,
    started: Instant,
    recorded: bool,
    head: Vec<u8>,
    tail: VecDeque<u8>,
    response_total: u64,
    truncated: bool,
    request_log: Option<RequestLog>,
}

impl TraceCollector {
    pub(super) fn append(&mut self, bytes: &[u8]) {
        self.response_total = self.response_total.saturating_add(bytes.len() as u64);
        if self.policy {
            let remaining = STREAM_LIMIT.saturating_sub(self.record.response_body.len());
            let take = bytes.len().min(remaining);
            self.record.response_body.extend_from_slice(&bytes[..take]);
            if take < bytes.len() {
                self.record.response_truncated = true;
            }
            return;
        }
        let head_remaining = TRACE_ABNORMAL_HEAD_BYTES.saturating_sub(self.head.len());
        let head_take = bytes.len().min(head_remaining);
        self.head.extend_from_slice(&bytes[..head_take]);
        let tail = &bytes[head_take..];
        if !tail.is_empty() {
            self.tail.extend(tail.iter().copied());
            while self.tail.len() > TRACE_ABNORMAL_TAIL_BYTES {
                self.tail.pop_front();
            }
        }
        if self.response_total > (TRACE_ABNORMAL_HEAD_BYTES + TRACE_ABNORMAL_TAIL_BYTES) as u64 {
            self.truncated = true;
            self.record.response_truncated = true;
        }
    }

    pub(super) fn finish(&mut self, result: &str) {
        if self.recorded {
            return;
        }
        self.recorded = true;
        if !self.policy {
            let mut body = std::mem::take(&mut self.head);
            if self.truncated {
                body.extend_from_slice(TRACE_TRUNCATION_MARKER);
            }
            body.extend(self.tail.drain(..));
            self.record.response_body = body;
        }
        self.record.result = result.to_string();
        self.record.elapsed_ms = self.started.elapsed().as_millis() as u64;
        let status = self.record.status;
        let policy = if self.policy {
            HttpLogFilter::All
        } else {
            HttpLogFilter::Abnormal
        };
        let _ = self.store.record(&self.record, policy);
        if let Some(mut request_log) = self.request_log.take() {
            request_log.finish(Some(status), result);
        }
    }
}

impl Drop for TraceCollector {
    fn drop(&mut self) {
        if !self.recorded {
            self.finish("client_disconnected");
        }
    }
}

fn header_map_to_btree(headers: &reqwest::header::HeaderMap) -> BTreeMap<String, String> {
    headers
        .iter()
        .filter_map(|(name, value)| {
            Some((name.as_str().to_string(), value.to_str().ok()?.to_string()))
        })
        .collect()
}

fn is_retryable_upstream_status(status: reqwest::StatusCode) -> bool {
    matches!(status.as_u16(), 502..=504)
}

fn upstream_retry_delay(retry_index: usize) -> Duration {
    UPSTREAM_RETRY_DELAYS
        .get(retry_index)
        .copied()
        .unwrap_or_else(|| {
            *UPSTREAM_RETRY_DELAYS
                .last()
                .expect("at least one retry delay")
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http_trace::HttpTraceRecord;
    use crate::logging::Logger;
    use std::sync::Arc;

    fn collector(store: HttpTraceStore, policy: bool) -> TraceCollector {
        TraceCollector {
            store,
            policy,
            record: HttpTraceRecord {
                id: "trace-1".to_string(),
                started_at: "2026-12-15T00:00:00+08:00".to_string(),
                method: "POST".to_string(),
                path: "/v1/chat/completions".to_string(),
                protocol: "chat".to_string(),
                stream: true,
                elapsed_ms: 0,
                status: 500,
                result: "in_progress".to_string(),
                request_headers: BTreeMap::new(),
                request_body: b"{}".to_vec(),
                request_truncated: false,
                response_headers: BTreeMap::new(),
                response_body: Vec::new(),
                response_truncated: false,
            },
            started: Instant::now(),
            recorded: false,
            head: Vec::new(),
            tail: VecDeque::new(),
            response_total: 0,
            truncated: false,
            request_log: None,
        }
    }

    #[test]
    fn abnormal_trace_keeps_head_and_tail_with_truncation_marker() {
        let temp = tempfile::tempdir().unwrap();
        let store = HttpTraceStore::new(temp.path());
        let mut trace = collector(store.clone(), false);
        let chunk = vec![b'a'; TRACE_ABNORMAL_HEAD_BYTES];
        trace.append(&chunk);
        trace.append(&vec![b'b'; TRACE_ABNORMAL_TAIL_BYTES + 1]);
        trace.finish("failed");

        let summary = store.list(10).unwrap().remove(0);
        assert!(summary.response_truncated);
        let paths = store.record_paths(&summary.id).unwrap();
        let response = std::fs::read_to_string(paths.response).unwrap();
        assert!(response.contains("[trace truncated]"));
        assert!(response.contains("bbbb"));
    }

    #[test]
    fn trace_collector_finishes_request_log_with_stream_error() {
        let temp = tempfile::tempdir().unwrap();
        let store = HttpTraceStore::new(temp.path());
        let logger = Arc::new(Logger::new(10));
        let mut request_log = RequestLog::new(Arc::clone(&logger), "chat");
        request_log.identify("GLM-5.3", true);
        request_log.announce();
        let mut trace = collector(store, false);
        trace.request_log = Some(request_log);

        trace.finish("stream_error");

        let messages = logger
            .recent(10)
            .into_iter()
            .map(|entry| entry.message)
            .filter(|message| message.starts_with("gateway request "))
            .collect::<Vec<_>>();
        assert_eq!(messages.len(), 2);
        assert!(messages[1].starts_with(
            "gateway request failed; protocol=chat model=GLM-5.3 stream=true status=500 result=stream_error"
        ));
    }

    #[test]
    fn dropping_trace_collector_logs_client_disconnect() {
        let temp = tempfile::tempdir().unwrap();
        let store = HttpTraceStore::new(temp.path());
        let logger = Arc::new(Logger::new(10));
        let mut request_log = RequestLog::new(Arc::clone(&logger), "responses");
        request_log.identify("GLM-5.3", false);
        request_log.announce();
        let mut trace = collector(store, false);
        trace.request_log = Some(request_log);

        drop(trace);

        let messages = logger
            .recent(10)
            .into_iter()
            .map(|entry| entry.message)
            .filter(|message| message.starts_with("gateway request "))
            .collect::<Vec<_>>();
        assert_eq!(messages.len(), 2);
        assert!(messages[1].starts_with(
            "gateway request interrupted; protocol=responses model=GLM-5.3 stream=false status=500 result=client_disconnected"
        ));
    }
}
