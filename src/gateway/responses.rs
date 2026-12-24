use super::request_log::RequestLog;
use super::router::{
    ensure_stream_usage, normalize_chat_roles, read_body, request_model, validate_model,
};
use super::session::{SessionIdentity, SessionRegistry};
use super::state::GatewayState;
use super::upstream::{decode_upstream_sse_error, header_map_to_btree, UpstreamResponseParts};
use super::GatewayError;
use axum::body::{Body, Bytes};
use axum::http::{header, HeaderValue, Response};
use axum::response::IntoResponse;
use axum::Json;
use futures_util::StreamExt;
use openai_compat::responses::{
    chat_to_responses, prepare_responses, ResponsesStream, TranslationOptions,
};
use serde_json::Value;
use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

const MAX_STREAM_BYTES: usize = 64 * 1024 * 1024;

pub(super) async fn handle_responses(
    state: GatewayState,
    headers: axum::http::HeaderMap,
    body: Body,
) -> Result<Response<Body>, GatewayError> {
    let mut request_log = RequestLog::new(Arc::clone(&state.logger), "responses");
    let client_headers = header_map_to_btree(&headers);
    let bytes = read_body(body).await?;
    let mut request: Value =
        serde_json::from_slice(&bytes).map_err(|error| GatewayError::InvalidRequest {
            code: "invalid_json",
            message: error.to_string(),
        })?;
    let model = request_model(&request)?;
    let downstream_stream = request
        .get("stream")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    request_log.identify(&model, downstream_stream);
    validate_model(&state, &model).await?;
    let session = state.sessions.resolve(&request, &headers, "responses");
    strip_previous_response_id_for_full_history(&mut request);
    let options = {
        let catalog = state.catalog.read().await;
        catalog
            .find(&model)
            .map_or_else(TranslationOptions::default, |_model| {
                TranslationOptions::new(false, false)
            })
    };
    let prepared = prepare_responses(&request, true, options).map_err(|error| {
        GatewayError::InvalidRequest {
            code: "invalid_request",
            message: format!("{}: {}", error.code(), error.message()),
        }
    })?;
    let shape = prepared.shape().clone();
    let mut chat = prepared.into_chat();
    normalize_chat_roles(&mut chat);
    chat["stream"] = Value::Bool(true);
    ensure_stream_usage(&mut chat);
    request_log.announce();
    let upstream = state
        .send_chat(
            &chat,
            session.clone(),
            "responses",
            request_log,
            client_headers,
        )
        .await?;
    if downstream_stream {
        Ok(responses_stream(
            upstream,
            model,
            shape,
            session,
            Arc::clone(&state.sessions),
        ))
    } else {
        let completion = state.aggregate(upstream, &model).await?;
        let response = chat_to_responses(&completion, &model, &shape).map_err(|error| {
            GatewayError::InvalidUpstream(format!("{}: {}", error.code(), error.message()))
        })?;
        if let Some(response_id) = response.get("id").and_then(Value::as_str) {
            state.sessions.remember_response(response_id, &session);
        }
        Ok(Json(response).into_response())
    }
}

fn strip_previous_response_id_for_full_history(request: &mut Value) {
    let has_full_history = request
        .get("input")
        .and_then(Value::as_array)
        .is_some_and(|items| {
            items.iter().any(|item| {
                item.get("role")
                    .and_then(Value::as_str)
                    .is_some_and(|role| matches!(role, "assistant" | "tool"))
                    || item
                        .get("type")
                        .and_then(Value::as_str)
                        .is_some_and(|kind| {
                            matches!(
                                kind,
                                "function_call"
                                    | "function_call_output"
                                    | "custom_tool_call"
                                    | "custom_tool_call_output"
                                    | "reasoning"
                            )
                        })
            })
        });
    if has_full_history {
        if let Some(object) = request.as_object_mut() {
            object.remove("previous_response_id");
        }
    }
}

struct StreamState {
    source: Pin<Box<dyn futures_util::Stream<Item = Result<Bytes, reqwest::Error>> + Send>>,
    translator: ResponsesStream,
    buffer: Vec<u8>,
    pending: VecDeque<Result<Bytes, std::io::Error>>,
    saw_done: bool,
    done: bool,
    bytes_received: usize,
    trace: Option<super::upstream::TraceCollector>,
    event_name: Option<String>,
    _session_guard: Option<super::upstream::SessionReleaseGuard>,
    rate_limit_guard: Option<super::rate_limit::AdmissionGuard>,
    retry_after: Option<Duration>,
}

fn responses_stream(
    upstream: super::upstream::UpstreamResponse,
    model: String,
    shape: openai_compat::responses::ToolShape,
    session: SessionIdentity,
    sessions: Arc<SessionRegistry>,
) -> Response<Body> {
    let UpstreamResponseParts {
        response,
        trace,
        session_guard,
        rate_limit_guard,
        retry_after,
    } = upstream.into_inner();
    let response_id = format!(
        "resp_{}_{}",
        chrono::Utc::now().timestamp_millis(),
        rand::random::<u64>()
    );
    sessions.remember_response(&response_id, &session);
    let state = StreamState {
        source: Box::pin(response.bytes_stream()),
        translator: ResponsesStream::with_shape(response_id, model, shape)
            .with_max_bytes(MAX_STREAM_BYTES),
        buffer: Vec::new(),
        pending: VecDeque::new(),
        saw_done: false,
        done: false,
        bytes_received: 0,
        trace,
        event_name: None,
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
                    state.bytes_received = state.bytes_received.saturating_add(chunk.len());
                    if state.bytes_received > MAX_STREAM_BYTES {
                        if let Some(trace) = state.trace.as_mut() {
                            trace.finish("failed");
                        }
                        for item in state
                            .translator
                            .fail("upstream_server_error", "upstream stream exceeds 64 MiB")
                        {
                            state.pending.push_back(Ok(item));
                        }
                        state.done = true;
                        continue;
                    }
                    state.buffer.extend_from_slice(&chunk);
                    let mut consumed = 0;
                    while let Some(relative) = state.buffer[consumed..]
                        .iter()
                        .position(|byte| *byte == b'\n')
                    {
                        let end = consumed + relative + 1;
                        let line = String::from_utf8_lossy(&state.buffer[consumed..end]);
                        consumed = end;
                        let trimmed = line.trim_end_matches(['\r', '\n']);
                        if trimmed.is_empty() {
                            state.event_name = None;
                            continue;
                        }
                        if let Some(event) = trimmed.strip_prefix("event:") {
                            state.event_name = Some(event.trim().to_string());
                            continue;
                        }
                        let Some(payload) = trimmed.strip_prefix("data:") else {
                            continue;
                        };
                        let payload = payload.trim();
                        if payload.is_empty() {
                            continue;
                        }
                        if let Some(error) =
                            decode_upstream_sse_error(payload, state.event_name.as_deref())
                        {
                            if error.rate_limited {
                                if let Some(guard) = state.rate_limit_guard.take() {
                                    guard.mark_rate_limited(state.retry_after);
                                }
                            }
                            if let Some(trace) = state.trace.as_mut() {
                                trace.set_failure_reason(&error.code);
                                trace.finish("failed");
                            }
                            let code = if error.rate_limited {
                                "rate_limit_exceeded"
                            } else {
                                error.code.as_str()
                            };
                            for item in state.translator.fail(code, error.message) {
                                state.pending.push_back(Ok(item));
                            }
                            state.done = true;
                            break;
                        }
                        if payload == "[DONE]" {
                            state.saw_done = true;
                            if let Some(trace) = state.trace.as_mut() {
                                trace.finish("completed");
                            }
                            for item in state.translator.finish() {
                                state.pending.push_back(Ok(item));
                            }
                            state.done = true;
                            break;
                        }
                        match serde_json::from_str::<Value>(payload) {
                            Ok(chunk) => {
                                for item in state.translator.push(&chunk) {
                                    state.pending.push_back(Ok(item));
                                }
                            }
                            Err(error) => {
                                if let Some(trace) = state.trace.as_mut() {
                                    trace.finish("failed");
                                }
                                for item in state.translator.fail(
                                    "upstream_server_error",
                                    format!("invalid upstream SSE JSON: {error}"),
                                ) {
                                    state.pending.push_back(Ok(item));
                                }
                                state.done = true;
                                break;
                            }
                        }
                    }
                    if consumed > 0 {
                        state.buffer.drain(..consumed);
                    }
                }
                Some(Err(error)) => {
                    if let Some(trace) = state.trace.as_mut() {
                        trace.finish("stream_error");
                    }
                    let items = if state.saw_done {
                        state.translator.finish()
                    } else {
                        state
                            .translator
                            .fail("upstream_network_error", error.to_string())
                    };
                    for item in items {
                        state.pending.push_back(Ok(item));
                    }
                    state.done = true;
                }
                None => {
                    if let Some(trace) = state.trace.as_mut() {
                        trace.finish(if state.saw_done {
                            "completed"
                        } else {
                            "incomplete"
                        });
                    }
                    let items = if state.saw_done {
                        state.translator.finish()
                    } else {
                        state
                            .translator
                            .fail("incomplete_stream", "upstream ended before [DONE]")
                    };
                    for item in items {
                        state.pending.push_back(Ok(item));
                    }
                    state.done = true;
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
