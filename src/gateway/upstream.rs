use super::rate_limit::{Admission, AdmissionError, AdmissionGuard};
use super::request_log::RequestLog;
use super::session::SessionIdentity;
use super::state::GatewayState;
use super::GatewayError;
use crate::deveco_api::{DevEcoApiError, CHAT_PATH, PLUGIN_VERSION};
use crate::http_trace::{HttpTraceRecord, HttpTraceStore};
use crate::settings::HttpLogFilter;
use axum::body::Body;
use axum::http::{header, HeaderValue, Response};
use futures_util::StreamExt;
use openai_compat::error::normalize_chat_error;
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

pub(super) struct UpstreamSseError {
    pub code: String,
    pub error_type: String,
    pub message: String,
    pub rate_limited: bool,
}

pub(super) fn decode_upstream_sse_error(
    payload: &str,
    event_name: Option<&str>,
) -> Option<UpstreamSseError> {
    let payload = payload.trim();
    if payload.is_empty() || payload == "[DONE]" {
        return None;
    }
    let value: Value = serde_json::from_str(payload).ok()?;
    let is_error_event = event_name == Some("error");
    let error_field = value.get("error").filter(|error| !error.is_null());
    let top_level_code = is_error_event
        .then(|| value.get("errorCode").or_else(|| value.get("code")))
        .flatten();
    if !is_error_event && error_field.is_none() {
        return None;
    }
    if error_field.is_none() && top_level_code.is_none() {
        return None;
    }
    let info = normalize_chat_error(Some(&value));
    let lower = format!("{} {}", info.message, info.error_type).to_ascii_lowercase();
    let rate_limited = info.error_type == "UserSessionLimitExceeded"
        || lower.contains("new session request rate exceeded")
        || lower.contains("rate limit");
    let (code, error_type) = if rate_limited {
        (
            "rate_limit_exceeded".to_string(),
            "rate_limit_error".to_string(),
        )
    } else {
        (
            info.code.unwrap_or_else(|| "upstream_error".to_string()),
            info.error_type,
        )
    };
    Some(UpstreamSseError {
        code,
        error_type,
        message: info.message,
        rate_limited,
    })
}

struct PassthroughState {
    source: std::pin::Pin<
        Box<dyn futures_util::Stream<Item = Result<bytes::Bytes, reqwest::Error>> + Send>,
    >,
    trace: Option<TraceCollector>,
    done: bool,
    line_buffer: Vec<u8>,
    frame: Vec<u8>,
    event_name: Option<String>,
    frame_error: Option<UpstreamSseError>,
    pending: VecDeque<Result<bytes::Bytes, std::io::Error>>,
    _session_guard: Option<SessionReleaseGuard>,
    rate_limit_guard: Option<AdmissionGuard>,
    retry_after: Option<Duration>,
}

impl PassthroughState {
    fn ingest_line(&mut self, line: &[u8]) -> bool {
        let line_text = String::from_utf8_lossy(line);
        let trimmed = line_text.trim_end_matches(['\r', '\n']);
        self.frame.extend_from_slice(line);
        if self.frame.len() > STREAM_LIMIT {
            self.fail_frame(
                "upstream_error",
                "upstream_error",
                "upstream SSE frame exceeds 64 MiB".to_string(),
                false,
            );
            return true;
        }
        if trimmed.is_empty() {
            self.finish_frame();
            return self.done;
        }
        if let Some(event) = trimmed.strip_prefix("event:") {
            self.event_name = Some(event.trim().to_string());
            return false;
        }
        if let Some(payload) = trimmed.strip_prefix("data:") {
            let payload = payload.trim();
            if !payload.is_empty() {
                if let Some(error) = decode_upstream_sse_error(payload, self.event_name.as_deref())
                {
                    if self.frame_error.is_none() {
                        self.frame_error = Some(error);
                    }
                }
            }
        }
        false
    }

    fn finish_frame(&mut self) {
        if let Some(error) = self.frame_error.take() {
            if error.rate_limited {
                if let Some(guard) = self.rate_limit_guard.take() {
                    guard.mark_rate_limited(self.retry_after);
                }
            }
            if let Some(trace) = self.trace.as_mut() {
                trace.set_failure_reason(&error.code);
            }
            if let Some(mut trace) = self.trace.take() {
                trace.finish("failed");
            }
            self.frame.clear();
            self.event_name = None;
            self.enqueue_error(
                &error.code,
                &error.error_type,
                error.message,
                error.rate_limited,
            );
            self.done = true;
            return;
        }
        self.event_name = None;
        if !self.frame.is_empty() {
            self.pending
                .push_back(Ok(bytes::Bytes::from(std::mem::take(&mut self.frame))));
        }
    }

    fn finish_stream(&mut self) {
        if !self.line_buffer.is_empty() {
            let line = std::mem::take(&mut self.line_buffer);
            if self.ingest_line(&line) {
                return;
            }
        }
        self.finish_frame();
        if self.done {
            return;
        }
        if let Some(mut trace) = self.trace.take() {
            trace.finish("completed");
        }
        self.done = true;
    }

    fn fail_frame(&mut self, code: &str, error_type: &str, message: String, retryable: bool) {
        if let Some(trace) = self.trace.as_mut() {
            trace.set_failure_reason(code);
        }
        if let Some(mut trace) = self.trace.take() {
            trace.finish("failed");
        }
        self.frame.clear();
        self.event_name = None;
        self.frame_error = None;
        self.enqueue_error(code, error_type, message, retryable);
        self.done = true;
    }

    fn enqueue_error(&mut self, code: &str, error_type: &str, message: String, retryable: bool) {
        let body = serde_json::json!({
            "error": {
                "message": message,
                "type": error_type,
                "param": null,
                "code": code,
                "retryable": retryable
            }
        });
        self.pending.push_back(Ok(bytes::Bytes::from(format!(
            "data: {body}\n\ndata: [DONE]\n\n"
        ))));
    }
}

pub struct UpstreamResponse {
    response: reqwest::Response,
    trace: Option<TraceCollector>,
    session_guard: Option<SessionReleaseGuard>,
    rate_limit_guard: Option<AdmissionGuard>,
    retry_after: Option<Duration>,
}

pub(super) struct UpstreamResponseParts {
    pub response: reqwest::Response,
    pub trace: Option<TraceCollector>,
    pub session_guard: Option<SessionReleaseGuard>,
    pub rate_limit_guard: Option<AdmissionGuard>,
    pub retry_after: Option<Duration>,
}

pub(super) struct SessionReleaseGuard {
    state: Option<GatewayState>,
    session: Option<SessionIdentity>,
    model: String,
}

impl SessionReleaseGuard {
    fn new(state: GatewayState, session: SessionIdentity, model: String) -> Self {
        Self {
            state: Some(state),
            session: Some(session),
            model,
        }
    }
}

impl Drop for SessionReleaseGuard {
    fn drop(&mut self) {
        let Some(state) = self.state.take() else {
            return;
        };
        let Some(session) = self.session.take() else {
            return;
        };
        let model = std::mem::take(&mut self.model);
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        handle.spawn(async move {
            let result = tokio::time::timeout(Duration::from_secs(5), async {
                let issued = state
                    .ensure_token()
                    .await
                    .map_err(|_| "token unavailable".to_string())?;
                state
                    .client
                    .exit_session_queue(
                        &issued.token,
                        &model,
                        &session.session_id,
                        &session.chat_id,
                        &session.task_id,
                    )
                    .await
                    .map_err(|error| error.to_string())
            })
            .await;
            match result {
                Ok(Ok(())) => {}
                Ok(Err(error)) => state
                    .logger
                    .log("warn", format!("gateway session exit failed: {error}")),
                Err(_) => state
                    .logger
                    .log("warn", "gateway session exit failed: timeout"),
            }
        });
    }
}

impl UpstreamResponse {
    pub fn passthrough(self) -> Response<Body> {
        let UpstreamResponseParts {
            response,
            trace,
            session_guard,
            rate_limit_guard,
            retry_after,
        } = self.into_inner();
        let state = PassthroughState {
            source: Box::pin(response.bytes_stream()),
            trace,
            done: false,
            line_buffer: Vec::new(),
            frame: Vec::new(),
            event_name: None,
            frame_error: None,
            pending: VecDeque::new(),
            _session_guard: session_guard,
            rate_limit_guard,
            retry_after,
        };
        let stream = futures_util::stream::unfold(state, |mut state| async move {
            loop {
                if let Some(item) = state.pending.pop_front() {
                    return Some((item, state));
                }
                if state.done {
                    return None;
                }
                match state.source.next().await {
                    Some(Ok(chunk)) => {
                        if let Some(trace) = state.trace.as_mut() {
                            trace.append(&chunk);
                        }
                        state.line_buffer.extend_from_slice(&chunk);
                        let mut consumed = 0;
                        while let Some(relative) = state.line_buffer[consumed..]
                            .iter()
                            .position(|byte| *byte == b'\n')
                        {
                            let end = consumed + relative + 1;
                            let line = state.line_buffer[consumed..end].to_vec();
                            consumed = end;
                            if state.ingest_line(&line) {
                                break;
                            }
                        }
                        if consumed > 0 {
                            state.line_buffer.drain(..consumed);
                        }
                        if !state.done && state.line_buffer.len() > STREAM_LIMIT {
                            state.fail_frame(
                                "upstream_error",
                                "upstream_error",
                                "upstream SSE frame exceeds 64 MiB".to_string(),
                                false,
                            );
                        }
                    }
                    Some(Err(error)) => {
                        if let Some(mut trace) = state.trace.take() {
                            trace.finish("stream_error");
                        }
                        state.done = true;
                        return Some((Err(std::io::Error::other(error.to_string())), state));
                    }
                    None => {
                        if !state.done {
                            state.finish_stream();
                        }
                    }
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

    pub fn into_inner(self) -> UpstreamResponseParts {
        UpstreamResponseParts {
            response: self.response,
            trace: self.trace,
            session_guard: self.session_guard,
            rate_limit_guard: self.rate_limit_guard,
            retry_after: self.retry_after,
        }
    }
}

impl GatewayState {
    pub(super) async fn send_chat(
        &self,
        request: &Value,
        session: SessionIdentity,
        protocol: &str,
        mut request_log: RequestLog,
        client_headers: BTreeMap<String, String>,
    ) -> Result<UpstreamResponse, GatewayError> {
        let mut issued = self.ensure_token().await?;
        let model = request
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let account = issued.user_name.clone();
        let session_guard = SessionReleaseGuard::new(self.clone(), session.clone(), model.clone());
        let request_body = serde_json::to_vec(request).unwrap_or_default();
        for attempt in 0..2 {
            let (response, rate_limit_guard) = self
                .send_chat_with_retries(
                    &issued.token,
                    request,
                    &session,
                    &account,
                    &model,
                    &mut request_log,
                )
                .await?;
            let status = response.status();
            let retry_after_header = response.headers().get(header::RETRY_AFTER).cloned();
            let retry_after = parse_retry_after(retry_after_header.as_ref());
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
                let upstream_headers = upstream_trace_headers(&issued.token, &session);
                let trace_context = TraceContext {
                    protocol,
                    request_body: &request_body,
                    client_headers: &client_headers,
                    request_headers: &upstream_headers,
                };
                let trace = self.trace_collector(
                    status.as_u16(),
                    response.headers(),
                    &trace_context,
                    Some(request_log),
                );
                return Ok(UpstreamResponse {
                    response,
                    trace: Some(trace),
                    session_guard: Some(session_guard),
                    rate_limit_guard: Some(rate_limit_guard),
                    retry_after,
                });
            }
            let status_code = status.as_u16();
            let body = response.text().await.unwrap_or_default();
            let error = DevEcoApiError::from_response(status_code, &body);
            if matches!(error, DevEcoApiError::RateLimited(_)) {
                request_log.set_failure_reason("rate_limit_exceeded");
                rate_limit_guard.mark_rate_limited(retry_after);
            }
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
            let upstream_headers = upstream_trace_headers(&issued.token, &session);
            let trace_context = TraceContext {
                protocol,
                request_body: &request_body,
                client_headers: &client_headers,
                request_headers: &upstream_headers,
            };
            self.record_failed_trace(
                status_code,
                &content_type,
                &body,
                &trace_context,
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
                .with_retry_after(retry_after_header.as_ref()));
            }
            self.logger.log(
                "warn",
                format!(
                    "upstream request failed status={} content_type={}",
                    status_code, content_type
                ),
            );
            return Err(GatewayError::Api(error).with_retry_after(retry_after_header.as_ref()));
        }
        request_log.finish(None, "failed");
        Err(GatewayError::Api(DevEcoApiError::InvalidToken))
    }

    async fn send_chat_with_retries(
        &self,
        token: &str,
        request: &Value,
        session: &SessionIdentity,
        account: &str,
        model: &str,
        request_log: &mut RequestLog,
    ) -> Result<(reqwest::Response, AdmissionGuard), GatewayError> {
        let mut retry_index = 0usize;
        let mut transport_retry_used = false;
        for attempt in 1..=UPSTREAM_MAX_ATTEMPTS {
            let Admission { mut guard, waited } =
                match self.rate_limits.acquire(account, model).await {
                    Ok(admission) => admission,
                    Err(error) => {
                        request_log.record_queue_wait(error.waited());
                        request_log.set_failure_reason("rate_limit_exceeded");
                        return Err(admission_error(error));
                    }
                };
            request_log.record_queue_wait(waited);
            guard.mark_dispatched();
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
                        drop(guard);
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    return Ok((response, guard));
                }
                Err(error) => {
                    let detail = error.to_string();
                    drop(guard);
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
        session: &SessionIdentity,
    ) -> Result<reqwest::Response, reqwest::Error> {
        let mut builder = self
            .client
            .http()
            .post(format!("{}{}", self.client.base_url(), CHAT_PATH))
            .bearer_auth(token);
        for (name, value) in chat_request_header_pairs(session) {
            builder = builder.header(name, value);
        }
        builder.json(request).send().await
    }

    pub(super) async fn aggregate(
        &self,
        upstream: UpstreamResponse,
        requested_model: &str,
    ) -> Result<Value, GatewayError> {
        let UpstreamResponseParts {
            response,
            trace,
            session_guard: _session_guard,
            rate_limit_guard,
            retry_after,
        } = upstream.into_inner();
        aggregate_response(
            response,
            requested_model.to_string(),
            trace,
            rate_limit_guard,
            retry_after,
            self.non_stream_timeout,
        )
        .await
    }

    fn trace_collector(
        &self,
        status: u16,
        response_headers: &reqwest::header::HeaderMap,
        context: &TraceContext<'_>,
        request_log: Option<RequestLog>,
    ) -> TraceCollector {
        TraceCollector {
            store: self.trace_store.clone(),
            policy: self.trace_policy.load(Ordering::SeqCst) == 1,
            record: HttpTraceRecord {
                id: Alphanumeric.sample_string(&mut rand::thread_rng(), 24),
                started_at: chrono::Local::now().to_rfc3339(),
                method: "POST".to_string(),
                path: if context.protocol == "responses" {
                    "/v1/responses".to_string()
                } else {
                    "/v1/chat/completions".to_string()
                },
                protocol: context.protocol.to_string(),
                stream: true,
                elapsed_ms: 0,
                status,
                result: "in_progress".to_string(),
                client_headers: context.client_headers.clone(),
                request_headers: context.request_headers.clone(),
                request_body: context.request_body.to_vec(),
                request_truncated: context.request_body.len() > STREAM_LIMIT,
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
        status: u16,
        content_type: &str,
        body: &str,
        context: &TraceContext<'_>,
        request_log: RequestLog,
    ) {
        let mut headers = reqwest::header::HeaderMap::new();
        if let Ok(value) = reqwest::header::HeaderValue::from_str(content_type) {
            headers.insert(reqwest::header::CONTENT_TYPE, value);
        }
        let mut trace = self.trace_collector(status, &headers, context, Some(request_log));
        trace.append(body.as_bytes());
        trace.finish("failed");
    }
}

struct TraceContext<'a> {
    protocol: &'a str,
    request_body: &'a [u8],
    client_headers: &'a BTreeMap<String, String>,
    request_headers: &'a BTreeMap<String, String>,
}

fn admission_error(error: AdmissionError) -> GatewayError {
    let seconds = retry_after_seconds(error.retry_after());
    let header = HeaderValue::from_str(&seconds.to_string()).ok();
    GatewayError::Api(DevEcoApiError::RateLimited(error.message().to_string()))
        .with_retry_after(header.as_ref())
}

fn parse_retry_after(value: Option<&HeaderValue>) -> Option<Duration> {
    let seconds = value?.to_str().ok()?.trim().parse::<u64>().ok()?;
    Some(Duration::from_secs(seconds))
}

fn retry_after_seconds(duration: Duration) -> u64 {
    let millis = duration.as_millis();
    let seconds = millis.saturating_add(999) / 1000;
    u64::try_from(seconds).unwrap_or(u64::MAX).max(1)
}

pub async fn aggregate_response(
    response: reqwest::Response,
    requested_model: String,
    mut trace: Option<TraceCollector>,
    mut rate_limit_guard: Option<AdmissionGuard>,
    retry_after: Option<Duration>,
    timeout: Duration,
) -> Result<Value, GatewayError> {
    let mut chunks = response.bytes_stream();
    let mut buffer = Vec::new();
    let mut event_name: Option<String> = None;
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
            let line = String::from_utf8_lossy(&buffer[consumed..end]).to_string();
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if trimmed.is_empty() {
                event_name = None;
            } else if let Some(event) = trimmed.strip_prefix("event:") {
                event_name = Some(event.trim().to_string());
            }
            let Some(payload) = trimmed.strip_prefix("data:") else {
                consumed = end;
                continue;
            };
            let payload = payload.trim();
            if payload.is_empty() {
                consumed = end;
                continue;
            }
            if let Some(error) = decode_upstream_sse_error(payload, event_name.as_deref()) {
                if error.rate_limited {
                    if let Some(guard) = rate_limit_guard.take() {
                        guard.mark_rate_limited(retry_after);
                    }
                }
                if let Some(trace) = trace.as_mut() {
                    trace.set_failure_reason(&error.code);
                    trace.finish("failed");
                }
                return Err(if error.rate_limited {
                    GatewayError::Api(DevEcoApiError::RateLimited(error.message))
                } else {
                    GatewayError::InvalidUpstream(format!("{}: {}", error.code, error.message))
                });
            }
            if let Err(error) =
                openai_compat::chat::process_sse_line(&mut accumulator, line.as_bytes())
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
        let trimmed = String::from_utf8_lossy(&buffer)
            .trim_end_matches(['\r', '\n'])
            .to_string();
        let payload = trimmed.strip_prefix("data:").unwrap_or("").trim();
        if payload.is_empty() {
            // Ignore trailing non-data SSE lines.
        } else if let Some(error) = decode_upstream_sse_error(payload, event_name.as_deref()) {
            if error.rate_limited {
                if let Some(guard) = rate_limit_guard.take() {
                    guard.mark_rate_limited(retry_after);
                }
            }
            if let Some(trace) = trace.as_mut() {
                trace.set_failure_reason(&error.code);
                trace.finish("failed");
            }
            return Err(if error.rate_limited {
                GatewayError::Api(DevEcoApiError::RateLimited(error.message))
            } else {
                GatewayError::InvalidUpstream(format!("{}: {}", error.code, error.message))
            });
        } else if let Err(error) =
            openai_compat::chat::process_sse_line(&mut accumulator, trimmed.as_bytes())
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
    pub(super) fn set_failure_reason(&mut self, reason: &str) {
        if let Some(request_log) = self.request_log.as_mut() {
            request_log.set_failure_reason(reason);
        }
    }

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

fn chat_request_header_pairs(session: &SessionIdentity) -> Vec<(&'static str, String)> {
    vec![
        ("User-Agent", format!("deveco/{PLUGIN_VERSION}")),
        ("Content-Type", "application/json".to_string()),
        ("Accept", "text/event-stream".to_string()),
        ("x-deveco-task", session.task_id.clone()),
        ("x-deveco-session", session.session_id.clone()),
        ("Session-Id", session.session_id.clone()),
        ("Chat-Id", session.chat_id.clone()),
        ("x-deveco-project", session.project_id.clone()),
        ("x-deveco-client", format!("deveco-code@{PLUGIN_VERSION}")),
        ("lang", "en".to_string()),
    ]
}

fn upstream_trace_headers(token: &str, session: &SessionIdentity) -> BTreeMap<String, String> {
    let mut headers = BTreeMap::new();
    headers.insert("authorization".to_string(), format!("Bearer {token}"));
    for (name, value) in chat_request_header_pairs(session) {
        headers.insert(name.to_string(), value);
    }
    headers
}

pub(super) fn header_map_to_btree(headers: &axum::http::HeaderMap) -> BTreeMap<String, String> {
    let mut output = BTreeMap::new();
    for (name, value) in headers {
        let name = name.as_str().to_string();
        let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
        output
            .entry(name)
            .and_modify(|existing: &mut String| {
                existing.push_str(", ");
                existing.push_str(&value);
            })
            .or_insert(value);
    }
    output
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
                client_headers: BTreeMap::new(),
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

    #[test]
    fn header_snapshot_preserves_duplicate_values() {
        let mut headers = axum::http::HeaderMap::new();
        headers.append("x-session-id", "first".parse().unwrap());
        headers.append("x-session-id", "second".parse().unwrap());
        headers.insert("User-Agent", "deepseek-harness/0.2.2".parse().unwrap());

        let snapshot = header_map_to_btree(&headers);

        assert_eq!(snapshot.get("x-session-id").unwrap(), "first, second");
        assert_eq!(
            snapshot.get("user-agent").unwrap(),
            "deepseek-harness/0.2.2"
        );
    }

    #[test]
    fn parses_numeric_retry_after_seconds() {
        let value = HeaderValue::from_static("7");
        assert_eq!(
            parse_retry_after(Some(&value)),
            Some(Duration::from_secs(7))
        );
        assert_eq!(
            parse_retry_after(Some(&HeaderValue::from_static("not-a-number"))),
            None
        );
    }
}
