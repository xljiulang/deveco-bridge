use super::state::GatewayState;
use super::upstream::header_map_to_btree;
use super::{request_log::RequestLog, responses, GatewayError};
use crate::deveco_api::ModelSummary;
use axum::body::{to_bytes, Body};
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, Method, Request, Response, StatusCode};
use axum::middleware::{self, Next};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use std::sync::Arc;

const BODY_LIMIT: usize = 64 * 1024 * 1024;

pub fn router(state: GatewayState) -> Router {
    Router::new()
        .route("/v1/models", get(handle_models))
        .route("/v1/models/{id}", get(handle_model))
        .route("/v1/chat/completions", post(handle_chat))
        .route("/v1/responses", post(handle_responses))
        .fallback(not_found)
        .layer(middleware::from_fn(origin_guard))
        .with_state(state)
}

async fn origin_guard(request: Request<Body>, next: Next) -> Response<Body> {
    let origin = request
        .headers()
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    if origin
        .as_deref()
        .is_some_and(|origin| !is_loopback_origin(origin))
    {
        return GatewayError::Forbidden {
            code: "origin_not_allowed",
            message: "仅允许本机页面或非浏览器客户端访问".to_string(),
        }
        .into_response();
    }
    if request.method() == Method::OPTIONS {
        let mut response = StatusCode::NO_CONTENT.into_response();
        add_cors(response.headers_mut(), origin.as_deref());
        return response;
    }
    let mut response = next.run(request).await;
    add_cors(response.headers_mut(), origin.as_deref());
    response
}

fn is_loopback_origin(origin: &str) -> bool {
    let Ok(url) = url::Url::parse(origin) else {
        return false;
    };
    matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "::1"))
}

fn add_cors(headers: &mut HeaderMap, origin: Option<&str>) {
    if let Some(origin) = origin {
        if let Ok(value) = header::HeaderValue::from_str(origin) {
            headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, value);
            headers.insert(header::VARY, header::HeaderValue::from_static("Origin"));
        }
    }
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        header::HeaderValue::from_static("GET,POST,OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        header::HeaderValue::from_static(
            "authorization,content-type,x-api-key,x-deveco-session,x-session-affinity",
        ),
    );
}

async fn handle_models(State(state): State<GatewayState>) -> Json<Value> {
    let catalog = state.catalog.read().await.clone();
    Json(json!({
        "object": "list",
        "data": catalog.models.into_iter().map(model_json).collect::<Vec<_>>()
    }))
}

async fn handle_model(
    State(state): State<GatewayState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let catalog = state.catalog.read().await;
    match catalog.find(&id) {
        Some(model) => Json(model_json(model.clone())).into_response(),
        None => GatewayError::ModelNotFound(id).into_response(),
    }
}

fn model_json(model: ModelSummary) -> Value {
    json!({
        "id": model.id,
        "object": "model",
        "created": 0,
        "owned_by": "deveco",
        "display_name": model.display_name,
        "description": model.description,
        "context_window": model.context_window,
        "max_output_tokens": model.max_output_tokens,
        "input_modalities": model.input_modalities,
        "supports_tools": model.supports_tools,
        "supports_streaming": model.supports_streaming,
        "supports_reasoning": model.supports_reasoning
    })
}

async fn handle_chat(
    State(state): State<GatewayState>,
    headers: HeaderMap,
    body: Body,
) -> Response<Body> {
    match handle_chat_inner(state, headers, body).await {
        Ok(response) => response,
        Err(error) => error.into_response(),
    }
}

async fn handle_chat_inner(
    state: GatewayState,
    headers: HeaderMap,
    body: Body,
) -> Result<Response<Body>, GatewayError> {
    let mut request_log = RequestLog::new(Arc::clone(&state.logger), "chat");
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
    let session = state.sessions.resolve(&request, &headers, "chat");
    normalize_chat_roles(&mut request);
    request["stream"] = Value::Bool(true);
    ensure_stream_usage(&mut request);
    request_log.announce();
    let upstream = state
        .send_chat(&request, session, "chat", request_log, client_headers)
        .await?;
    if downstream_stream {
        Ok(upstream.passthrough())
    } else {
        let completion = state.aggregate(upstream, &model).await?;
        Ok(Json(completion).into_response())
    }
}

async fn handle_responses(
    State(state): State<GatewayState>,
    headers: HeaderMap,
    body: Body,
) -> Response<Body> {
    match responses::handle_responses(state, headers, body).await {
        Ok(response) => response,
        Err(error) => error.into_response(),
    }
}

pub(super) async fn read_body(body: Body) -> Result<bytes::Bytes, GatewayError> {
    to_bytes(body, BODY_LIMIT)
        .await
        .map_err(|error| GatewayError::InvalidRequest {
            code: "invalid_body",
            message: error.to_string(),
        })
}

pub(super) fn request_model(request: &Value) -> Result<String, GatewayError> {
    request
        .get("model")
        .and_then(Value::as_str)
        .filter(|model| !model.trim().is_empty())
        .map(str::to_string)
        .ok_or_else(|| GatewayError::InvalidRequest {
            code: "missing_model",
            message: "请求缺少 model".to_string(),
        })
}

pub(super) async fn validate_model(state: &GatewayState, model: &str) -> Result<(), GatewayError> {
    let catalog = state.catalog.read().await;
    if catalog.find(model).is_some() {
        Ok(())
    } else {
        Err(GatewayError::ModelNotFound(model.to_string()))
    }
}

pub(super) fn ensure_stream_usage(request: &mut Value) {
    let Some(object) = request.as_object_mut() else {
        return;
    };
    match object
        .get_mut("stream_options")
        .and_then(Value::as_object_mut)
    {
        Some(options) => {
            options.insert("include_usage".to_string(), Value::Bool(true));
        }
        None => {
            object.insert("stream_options".to_string(), json!({"include_usage": true}));
        }
    }
}

pub fn normalize_chat_roles(request: &mut Value) {
    let Some(messages) = request.get_mut("messages").and_then(Value::as_array_mut) else {
        return;
    };
    for message in messages {
        if message
            .get("role")
            .and_then(Value::as_str)
            .is_some_and(|role| role.eq_ignore_ascii_case("developer"))
        {
            message["role"] = Value::String("system".to_string());
        }
    }
}

async fn not_found() -> impl IntoResponse {
    (
        StatusCode::NOT_FOUND,
        Json(
            json!({"error":{"message":"Not Found","type":"invalid_request_error","param":null,"code":"not_found"}}),
        ),
    )
}
