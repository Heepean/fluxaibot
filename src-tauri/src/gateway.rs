//! Local HTTP gateway that forwards requests only to the active runtime.

use axum::{
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, State},
    http::{header, HeaderMap, HeaderValue, Method, Response, StatusCode},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::RwLock;
use tower_http::cors::{AllowOrigin, CorsLayer};
use uuid::Uuid;

use crate::app_state::AppState;
use crate::domain::{CapabilityDocument, ModelRecord, RuntimeState};
use crate::runtime::gpu::{ComputeDevice, RuntimeBackend};
use crate::runtime::{KvCacheMode, LoadMode};
use crate::security::TokenManager;
use crate::storage::Storage;

const MAX_REQUEST_BYTES: usize = 64 * 1024 * 1024;
const MODEL_GENERATION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30 * 60);
const OLLAMA_BASE_URL: &str = "http://127.0.0.1:11434";
const ACTIVE_MODEL_ALIAS: &str = "fluxaibot:active";

pub struct GatewayState {
    pub token: Arc<TokenManager>,
    pub capabilities: Arc<RwLock<CapabilityDocument>>,
    pub runtime_state: Arc<RwLock<RuntimeState>>,
    pub runtime_backend: Arc<RwLock<Option<RuntimeBackend>>>,
    pub compute_device: Arc<RwLock<Option<ComputeDevice>>>,
    pub runtime_warning: Arc<RwLock<Option<String>>>,
    pub active_model: Arc<RwLock<Option<ModelRecord>>>,
    pub runtime_context_tokens: Arc<RwLock<u32>>,
    pub runtime_effective_context_tokens: Arc<RwLock<Option<u32>>>,
    pub runtime_kv_cache: Arc<RwLock<KvCacheMode>>,
    pub runtime_effective_kv_cache: Arc<RwLock<Option<KvCacheMode>>>,
    pub runtime_effective_load_mode: Arc<RwLock<Option<LoadMode>>>,
    pub storage: Option<Arc<Storage>>,
    pub lm_studio: Arc<crate::runtime::lm_studio::LmStudioManager>,
    pub lm_studio_api_key: Option<String>,
    pub ollama_base_url: String,
    pub runtime_base_url: String,
    pub http_client: reqwest::Client,
}

impl GatewayState {
    pub fn from_app(app: &AppState) -> Self {
        Self {
            token: app.token.clone(),
            capabilities: app.capabilities.clone(),
            runtime_state: app.runtime_state.clone(),
            runtime_backend: app.runtime_backend.clone(),
            compute_device: app.compute_device.clone(),
            runtime_warning: app.runtime_warning.clone(),
            active_model: app.active_model.clone(),
            runtime_context_tokens: app.runtime_context_tokens.clone(),
            runtime_effective_context_tokens: app.runtime_effective_context_tokens.clone(),
            runtime_kv_cache: app.runtime_kv_cache.clone(),
            runtime_effective_kv_cache: app.runtime_effective_kv_cache.clone(),
            runtime_effective_load_mode: app.runtime_effective_load_mode.clone(),
            storage: Some(app.storage.clone()),
            lm_studio: app.lm_studio.clone(),
            lm_studio_api_key: std::env::var("LMSTUDIO_API_KEY")
                .ok()
                .filter(|key| !key.is_empty()),
            ollama_base_url: OLLAMA_BASE_URL.to_string(),
            runtime_base_url: format!("http://127.0.0.1:{}", app.runtime_port),
            http_client: app.http_client.clone(),
        }
    }
}

pub fn build_router(state: Arc<GatewayState>) -> Router {
    let app_origins = vec![
        HeaderValue::from_static("tauri://localhost"),
        HeaderValue::from_static("http://tauri.localhost"),
        HeaderValue::from_static("https://tauri.localhost"),
    ];
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(app_origins))
        .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
        .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE]);

    Router::new()
        .route("/", get(gateway_info))
        .route("/health", get(health))
        .route("/v1/models", get(list_models))
        .route("/v1/chat/completions", post(chat_completions))
        .route("/mcp", get(memory_mcp_get).post(memory_mcp_post))
        .route("/hub/v1/capabilities", get(capabilities))
        .route("/hub/v1/status", get(status))
        .layer(cors)
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        .with_state(state)
}

async fn gateway_info() -> Json<Value> {
    Json(json!({
        "service": "FluxAiBot local API gateway",
        "status": "ok",
        "authentication": "Bearer token required for model endpoints",
        "endpoints": [
            "/health",
            "/v1/models",
            "/v1/chat/completions",
            "/mcp",
            "/hub/v1/capabilities",
            "/hub/v1/status"
        ]
    }))
}

async fn health() -> Json<Value> {
    Json(json!({"status": "ok"}))
}

async fn memory_mcp_get(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
) -> Response<Body> {
    if !valid_mcp_origin(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !authorized(&state, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    StatusCode::METHOD_NOT_ALLOWED.into_response()
}

async fn memory_mcp_post(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
    Json(message): Json<Value>,
) -> Response<Body> {
    if !valid_mcp_origin(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !authorized(&state, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    let method = message
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if method.starts_with("notifications/") || message.get("id").is_none() {
        return StatusCode::ACCEPTED.into_response();
    }
    let id = message.get("id").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => {
            let protocol_version = message
                .pointer("/params/protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("2025-03-26");
            Ok(json!({
                "protocolVersion": protocol_version,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "fluxaibot-memory", "version": env!("CARGO_PKG_VERSION")}
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(memory_tools()),
        "tools/call" => call_memory_tool(&state, &message).await,
        _ => {
            return Json(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {"code": -32601, "message": "Method not found"}
            }))
            .into_response();
        }
    };

    match result {
        Ok(result) => Json(json!({"jsonrpc": "2.0", "id": id, "result": result})).into_response(),
        Err(error) => Json(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "isError": true,
                "content": [{"type": "text", "text": error}]
            }
        }))
        .into_response(),
    }
}

fn valid_mcp_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN) else {
        return true;
    };
    let Ok(origin) = origin.to_str() else {
        return false;
    };
    url::Url::parse(origin).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && matches!(
                url.host_str(),
                Some("127.0.0.1" | "localhost" | "tauri.localhost")
            )
    })
}

fn memory_tools() -> Value {
    json!({
        "tools": [
            {
                "name": "memory_search",
                "description": "At the start of work, search saved project memory for prior decisions, constraints, and progress. Use the exact workspace/project path as project. Returns at most five relevant excerpts, each capped at 2500 characters to conserve context.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "project": {"type": "string", "description": "Exact project/workspace path or stable project key"},
                        "query": {"type": "string", "description": "A few names or keywords to find relevant prior notes"},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 5}
                    },
                    "required": ["project", "query"],
                    "additionalProperties": false
                }
            },
            {
                "name": "memory_store",
                "description": "Save a concise, durable project fact, decision, constraint, or next step for future sessions. Never store credentials, secrets, or private personal data. Split long notes into focused entries.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "project": {"type": "string", "description": "Exact project/workspace path or stable project key"},
                        "content": {"type": "string", "description": "One concise note, at most 16000 characters"},
                        "tags": {"type": "string", "description": "Optional short search tags"}
                    },
                    "required": ["project", "content"],
                    "additionalProperties": false
                }
            }
        ]
    })
}

async fn call_memory_tool(state: &GatewayState, message: &Value) -> Result<Value, String> {
    let name = message
        .pointer("/params/name")
        .and_then(Value::as_str)
        .ok_or_else(|| "Tool name is required".to_string())?;
    let arguments = message
        .pointer("/params/arguments")
        .and_then(Value::as_object)
        .ok_or_else(|| "Tool arguments must be an object".to_string())?;
    let project = arguments
        .get("project")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty() && value.chars().count() <= 512)
        .ok_or_else(|| "Project key is required and must be at most 512 characters".to_string())?;
    let storage = state
        .storage
        .as_ref()
        .ok_or_else(|| "Project memory storage is unavailable".to_string())?;

    let output = match name {
        "memory_search" => {
            let query = arguments
                .get("query")
                .and_then(Value::as_str)
                .filter(|value| value.chars().count() <= 500)
                .ok_or_else(|| {
                    "Search query is required and must be at most 500 characters".to_string()
                })?;
            let limit = arguments
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(5)
                .clamp(1, 5) as u32;
            let mut entries = storage.search_project_memory(project, query, limit).await?;
            for entry in &mut entries {
                if entry.content.chars().count() > 2500 {
                    let end = entry
                        .content
                        .char_indices()
                        .nth(2500)
                        .map(|(index, _)| index)
                        .unwrap_or(entry.content.len());
                    entry.content.truncate(end);
                    entry.content.push_str("… [truncated]");
                }
            }
            serde_json::to_string(&entries)
                .map_err(|error| format!("Failed to encode memory search results: {error}"))?
        }
        "memory_store" => {
            let content = arguments
                .get("content")
                .and_then(Value::as_str)
                .filter(|value| !value.trim().is_empty() && value.chars().count() <= 16_000)
                .ok_or_else(|| {
                    "Memory content is required and must be at most 16000 characters".to_string()
                })?;
            let tags = arguments
                .get("tags")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if tags.chars().count() > 500 {
                return Err("Memory tags must be at most 500 characters".to_string());
            }
            let entry = storage.store_project_memory(project, content, tags).await?;
            serde_json::to_string(&json!({
                "stored": true,
                "id": entry.id,
                "project": entry.project_key,
                "created_at": entry.created_at
            }))
            .map_err(|error| format!("Failed to encode memory save result: {error}"))?
        }
        _ => return Err(format!("Unknown memory tool: {name}")),
    };
    Ok(json!({
        "isError": false,
        "content": [{"type": "text", "text": output}]
    }))
}

async fn capabilities(State(state): State<Arc<GatewayState>>) -> Json<CapabilityDocument> {
    Json(state.capabilities.read().await.clone())
}

async fn status(State(state): State<Arc<GatewayState>>) -> Json<Value> {
    let runtime_state = state.runtime_state.read().await.as_str().to_string();
    let runtime_backend = state
        .runtime_backend
        .read()
        .await
        .map(|backend| backend.as_str());
    let compute_device = state.compute_device.read().await.clone();
    let runtime_warning = state.runtime_warning.read().await.clone();
    let active_model = state
        .active_model
        .read()
        .await
        .as_ref()
        .map(|model| json!({"id": model.id, "display_name": model.display_name}));
    Json(json!({
        "runtime_state": runtime_state,
        "runtime_backend": runtime_backend,
        "compute_device": compute_device,
        "runtime_warning": runtime_warning,
        "runtime_effective_context_tokens": *state.runtime_effective_context_tokens.read().await,
        "runtime_kv_cache": state.runtime_kv_cache.read().await.as_str(),
        "runtime_effective_kv_cache": state
            .runtime_effective_kv_cache
            .read()
            .await
            .map(|mode| mode.as_str()),
        "runtime_load_mode": state
            .runtime_effective_load_mode
            .read()
            .await
            .map(|mode| mode.as_str()),
        "active_model": active_model,
        "token_required": true,
    }))
}

async fn list_models(State(state): State<Arc<GatewayState>>, headers: HeaderMap) -> Response<Body> {
    let request_id = Uuid::new_v4().simple().to_string();
    if !authorized(&state, &headers) {
        return api_error(
            StatusCode::UNAUTHORIZED,
            "authentication_error",
            "invalid_api_key",
            "A valid bearer token is required",
            request_id,
        );
    }

    match model_catalog(&state).await {
        Ok(models) => Json(json!({"object": "list", "data": models})).into_response(),
        Err(_) => api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "server_error",
            "runtime_unavailable",
            "No local model backend is available",
            request_id,
        ),
    }
}

pub async fn model_catalog(state: &GatewayState) -> Result<Vec<Value>, String> {
    let mut models = Vec::new();
    let mut backend_available = false;

    if *state.runtime_state.read().await == RuntimeState::Ready {
        if let Some(model) = state.active_model.read().await.as_ref() {
            backend_available = true;
            let context_length = state
                .runtime_effective_context_tokens
                .read()
                .await
                .unwrap_or(*state.runtime_context_tokens.read().await);
            models.push(json!({
                "id": model.id,
                "name": model.display_name,
                "context_length": context_length,
                "object": "model",
                "owned_by": "fluxaibot"
            }));
            models.push(json!({
                "id": ACTIVE_MODEL_ALIAS,
                "name": format!("{} (active model)", model.display_name),
                "context_length": context_length,
                "object": "model",
                "owned_by": "fluxaibot"
            }));
        }
    }

    match ollama_models(state).await {
        Ok(ollama_models) => {
            backend_available = true;
            models.extend(ollama_models);
        }
        Err(error) => tracing::warn!(error = %error, "Ollama model service is unavailable"),
    }

    match state.lm_studio.status().await {
        Ok(status) if status.server_running => {
            if status.server_port.is_some() {
                backend_available = true;
                models.extend(
                    status
                        .models
                        .into_iter()
                        .filter(|model| model.loaded)
                        .filter_map(|model| {
                            model.model_id.map(|id| {
                                json!({
                                    "id": format!("lmstudio:{id}"),
                                    "name": model.display_name,
                                    "object": "model",
                                    "owned_by": "lmstudio"
                                })
                            })
                        }),
                );
            }
        }
        Ok(_) => {}
        Err(error) => tracing::warn!(error = %error, "Could not query LM Studio models"),
    }

    if backend_available {
        Ok(models)
    } else {
        Err("No local model backend is available".to_string())
    }
}

async fn ollama_models(state: &GatewayState) -> Result<Vec<Value>, String> {
    let response = state
        .http_client
        .get(format!("{}/api/tags", state.ollama_base_url))
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await
        .map_err(|error| format!("Could not reach Ollama: {error}"))?
        .error_for_status()
        .map_err(|error| format!("Ollama rejected the model-list request: {error}"))?;
    let payload: Value = response
        .json()
        .await
        .map_err(|error| format!("Ollama returned invalid model data: {error}"))?;
    let entries = payload
        .get("models")
        .and_then(Value::as_array)
        .ok_or_else(|| "Ollama model list did not contain a models array".to_string())?;
    entries
        .iter()
        .map(|entry| {
            let id = entry
                .get("name")
                .and_then(Value::as_str)
                .filter(|name| !name.is_empty())
                .ok_or_else(|| "Ollama returned a model without a name".to_string())?;
            Ok(json!({
                "id": format!("ollama:{id}"),
                "name": id,
                "object": "model",
                "owned_by": "ollama"
            }))
        })
        .collect()
}

async fn chat_completions(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response<Body> {
    let request_id = Uuid::new_v4().simple().to_string();
    if !authorized(&state, &headers) {
        return api_error(
            StatusCode::UNAUTHORIZED,
            "authentication_error",
            "invalid_api_key",
            "A valid bearer token is required",
            request_id,
        );
    }

    let mut request_body: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "invalid_request_error",
                "invalid_json",
                "The request body must be valid JSON",
                request_id,
            );
        }
    };
    let Some(requested_model) = request_body
        .get("model")
        .and_then(Value::as_str)
        .map(str::to_string)
    else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "model_required",
            "A model id is required",
            request_id,
        );
    };
    if !request_body
        .get("messages")
        .and_then(Value::as_array)
        .is_some_and(|messages| !messages.is_empty())
    {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "messages_required",
            "At least one chat message is required",
            request_id,
        );
    }

    let (base_url, model_id, upstream_api_key) = match resolve_model(&state, &requested_model).await
    {
        Ok(model) => model,
        Err((status, code, message)) => {
            return api_error(status, "invalid_request_error", code, message, request_id);
        }
    };
    if base_url == state.runtime_base_url {
        let Some(messages) = request_body
            .get_mut("messages")
            .and_then(Value::as_array_mut)
        else {
            return api_error(
                StatusCode::BAD_REQUEST,
                "invalid_request_error",
                "messages_required",
                "At least one chat message is required",
                request_id,
            );
        };
        if let Err(message) = normalize_builtin_chat_messages(messages) {
            return api_error(
                StatusCode::BAD_REQUEST,
                "invalid_request_error",
                "chat_messages_must_alternate",
                message,
                request_id,
            );
        }
    }
    request_body["model"] = json!(model_id);
    let forwarded_body = match serde_json::to_vec(&request_body) {
        Ok(body) => body,
        Err(_) => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "invalid_request_error",
                "invalid_json",
                "The request body could not be encoded",
                request_id,
            );
        }
    };
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .cloned()
        .unwrap_or_else(|| HeaderValue::from_static("application/json"));
    let mut request = state
        .http_client
        .post(format!("{base_url}/v1/chat/completions"))
        .header(header::CONTENT_TYPE, content_type)
        .body(forwarded_body)
        .timeout(MODEL_GENERATION_TIMEOUT);
    if let Some(api_key) = upstream_api_key {
        request = request.bearer_auth(api_key);
    }
    match request.send().await {
        Ok(response) if response.status().is_success() => forward_response(response),
        Ok(response)
            if requested_model.starts_with("lmstudio:")
                && matches!(
                    response.status(),
                    StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
                ) =>
        {
            api_error(
                StatusCode::BAD_GATEWAY,
                "server_error",
                "upstream_authentication_error",
                "LM Studio rejected its API key; verify LMSTUDIO_API_KEY in FluxAiBot's environment",
                request_id,
            )
        }
        Ok(response) => forward_response(response),
        Err(error) => {
            tracing::warn!(error = %error, "Local model runtime request failed");
            api_error(
                StatusCode::BAD_GATEWAY,
                "server_error",
                "runtime_unreachable",
                "The model runtime could not be reached",
                request_id,
            )
        }
    }
}

fn normalize_builtin_chat_messages(messages: &mut Vec<Value>) -> Result<(), &'static str> {
    let mut normalized: Vec<Value> = Vec::with_capacity(messages.len());
    let mut system_message: Option<Value> = None;
    let mut conversation_started = false;

    for mut message in std::mem::take(messages) {
        let role = message
            .get("role")
            .and_then(Value::as_str)
            .ok_or("Every chat message must have a role")?;

        match role {
            "system" | "developer" if !conversation_started => {
                message["role"] = json!("system");
                if let Some(previous) = system_message.as_mut() {
                    if !merge_adjacent_messages(previous, &message) {
                        return Err(
                            "FluxAiBot could not safely combine the leading system and developer instructions",
                        );
                    }
                } else {
                    system_message = Some(message);
                }
            }
            "system" | "developer" => {
                return Err(
                    "System and developer messages must precede user and assistant messages for this model",
                );
            }
            "user" | "assistant" => {
                conversation_started = true;
                if let Some(previous) = normalized.last_mut() {
                    if previous.get("role").and_then(Value::as_str) == Some(role) {
                        if !merge_adjacent_messages(previous, &message) {
                            return Err(
                                "This model requires alternating user and assistant messages; FluxAiBot could not safely combine consecutive messages",
                            );
                        }
                        continue;
                    }
                }
                normalized.push(message);
            }
            _ => {
                conversation_started = true;
                normalized.push(message);
            }
        }
    }

    if let Some(system_message) = system_message {
        normalized.insert(0, system_message);
    }
    *messages = normalized;
    Ok(())
}

fn merge_adjacent_messages(previous: &mut Value, next: &Value) -> bool {
    let Some(previous_object) = previous.as_object() else {
        return false;
    };
    let Some(next_object) = next.as_object() else {
        return false;
    };
    if previous_object.contains_key("tool_calls") || next_object.contains_key("tool_calls") {
        return false;
    }

    let mut previous_metadata = previous_object.clone();
    previous_metadata.remove("role");
    previous_metadata.remove("content");
    let mut next_metadata = next_object.clone();
    next_metadata.remove("role");
    next_metadata.remove("content");
    if previous_metadata != next_metadata {
        return false;
    }

    let Some(content) =
        merge_message_content(previous_object.get("content"), next_object.get("content"))
    else {
        return false;
    };
    previous["content"] = content;
    true
}

fn merge_message_content(previous: Option<&Value>, next: Option<&Value>) -> Option<Value> {
    let previous = previous?;
    let next = next?;
    match (previous, next) {
        (Value::String(previous), Value::String(next)) => {
            Some(Value::String(format!("{previous}\n\n{next}")))
        }
        (Value::Array(previous), Value::Array(next)) => {
            let mut merged = previous.clone();
            merged.push(json!({"type": "text", "text": "\n\n"}));
            merged.extend(next.iter().cloned());
            Some(Value::Array(merged))
        }
        (Value::String(previous), Value::Array(next)) => {
            let mut merged = vec![json!({"type": "text", "text": previous})];
            merged.push(json!({"type": "text", "text": "\n\n"}));
            merged.extend(next.iter().cloned());
            Some(Value::Array(merged))
        }
        (Value::Array(previous), Value::String(next)) => {
            let mut merged = previous.clone();
            merged.push(json!({"type": "text", "text": "\n\n"}));
            merged.push(json!({"type": "text", "text": next}));
            Some(Value::Array(merged))
        }
        _ => None,
    }
}

async fn resolve_model(
    state: &GatewayState,
    requested_model: &str,
) -> Result<(String, String, Option<String>), (StatusCode, &'static str, &'static str)> {
    if let Some(model_id) = requested_model.strip_prefix("ollama:") {
        if model_id.is_empty() {
            return Err((
                StatusCode::NOT_FOUND,
                "model_not_loaded",
                "The requested Ollama model is not available",
            ));
        }
        let models = ollama_models(state).await.map_err(|_| {
            (
                StatusCode::BAD_GATEWAY,
                "runtime_unreachable",
                "The Ollama model service could not be reached",
            )
        })?;
        if !models.iter().any(|model| {
            model.get("id").and_then(Value::as_str) == Some(format!("ollama:{model_id}").as_str())
        }) {
            return Err((
                StatusCode::NOT_FOUND,
                "model_not_loaded",
                "The requested Ollama model is not available",
            ));
        }
        return Ok((state.ollama_base_url.clone(), model_id.to_string(), None));
    }

    if requested_model == ACTIVE_MODEL_ALIAS {
        if *state.runtime_state.read().await != RuntimeState::Ready {
            return Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "runtime_unavailable",
                "The FluxAiBot model runtime is not ready",
            ));
        }
        let model_id = state
            .active_model
            .read()
            .await
            .as_ref()
            .map(|model| model.id.clone())
            .ok_or((
                StatusCode::SERVICE_UNAVAILABLE,
                "runtime_unavailable",
                "No active FluxAiBot model is available",
            ))?;
        return Ok((
            state.runtime_base_url.clone(),
            model_id,
            Some(state.token.token().to_string()),
        ));
    }

    if let Some(model_id) = requested_model.strip_prefix("lmstudio:") {
        let status = state.lm_studio.status().await.map_err(|_| {
            (
                StatusCode::BAD_GATEWAY,
                "runtime_unreachable",
                "LM Studio status could not be queried",
            )
        })?;
        let loaded = status.server_running
            && status.server_port.is_some()
            && status
                .models
                .iter()
                .any(|model| model.loaded && model.model_id.as_deref() == Some(model_id));
        if !loaded {
            return Err((
                StatusCode::NOT_FOUND,
                "model_not_loaded",
                "The requested LM Studio model is not loaded",
            ));
        }
        let port = status.server_port.ok_or((
            StatusCode::SERVICE_UNAVAILABLE,
            "runtime_unavailable",
            "The LM Studio server port is unavailable",
        ))?;
        return Ok((
            format!("http://127.0.0.1:{port}"),
            model_id.to_string(),
            state.lm_studio_api_key.clone(),
        ));
    }

    let active_model_id = state
        .active_model
        .read()
        .await
        .as_ref()
        .map(|model| model.id.clone());
    if *state.runtime_state.read().await != RuntimeState::Ready {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "runtime_unavailable",
            "The FluxAiBot model runtime is not ready",
        ));
    }
    if active_model_id.as_deref() != Some(requested_model) {
        return Err((
            StatusCode::NOT_FOUND,
            "model_not_loaded",
            "The requested model is not active in FluxAiBot",
        ));
    }
    Ok((
        state.runtime_base_url.clone(),
        requested_model.to_string(),
        Some(state.token.token().to_string()),
    ))
}

fn authorized(state: &GatewayState, headers: &HeaderMap) -> bool {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .is_some_and(|candidate| state.token.verify(candidate))
}

fn forward_response(upstream: reqwest::Response) -> Response<Body> {
    let status = upstream.status();
    let content_type = upstream.headers().get(header::CONTENT_TYPE).cloned();
    let mut response = Response::new(Body::from_stream(upstream.bytes_stream()));
    *response.status_mut() = status;
    if let Some(content_type) = content_type {
        response
            .headers_mut()
            .insert(header::CONTENT_TYPE, content_type);
    }
    response
}

fn api_error(
    status: StatusCode,
    error_type: &str,
    code: &str,
    message: &str,
    request_id: String,
) -> Response<Body> {
    (
        status,
        Json(json!({
            "error": {
                "type": error_type,
                "code": code,
                "message": message,
                "request_id": request_id,
            }
        })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use axum::routing::{get, post};
    use http::Request;
    use std::path::PathBuf;
    use tower::ServiceExt;

    fn test_state(
        base_url: &str,
        runtime_state: RuntimeState,
        model_id: &str,
    ) -> Arc<GatewayState> {
        let model = (!model_id.is_empty()).then(|| ModelRecord {
            id: model_id.to_string(),
            display_name: "test model".to_string(),
            file_path: PathBuf::from("test.gguf"),
            size_bytes: 0,
            modified_unix_nanos: 0,
            architecture: None,
            quantization: None,
            context_metadata: None,
            supports_chat: true,
            supports_streaming: true,
            supports_tools: false,
            supports_vision: false,
            supports_embeddings: false,
            notes: None,
            last_verified: None,
        });
        Arc::new(GatewayState {
            token: Arc::new(TokenManager::with_token("test-token".to_string())),
            capabilities: Arc::new(RwLock::new(CapabilityDocument {
                protocols: vec!["openai-chat-completions".to_string()],
                endpoints: vec!["/v1/models".to_string(), "/v1/chat/completions".to_string()],
                model_capabilities: vec!["chat".to_string(), "streaming".to_string()],
            })),
            runtime_state: Arc::new(RwLock::new(runtime_state)),
            runtime_backend: Arc::new(RwLock::new(None)),
            compute_device: Arc::new(RwLock::new(None)),
            runtime_warning: Arc::new(RwLock::new(None)),
            active_model: Arc::new(RwLock::new(model)),
            runtime_context_tokens: Arc::new(RwLock::new(8192)),
            runtime_effective_context_tokens: Arc::new(RwLock::new(None)),
            runtime_kv_cache: Arc::new(RwLock::new(KvCacheMode::Auto)),
            runtime_effective_kv_cache: Arc::new(RwLock::new(None)),
            runtime_effective_load_mode: Arc::new(RwLock::new(None)),
            storage: None,
            lm_studio: Arc::new(crate::runtime::lm_studio::LmStudioManager::new()),
            lm_studio_api_key: None,
            ollama_base_url: OLLAMA_BASE_URL.to_string(),
            runtime_base_url: base_url.to_string(),
            http_client: reqwest::Client::new(),
        })
    }

    #[tokio::test]
    async fn api_rejects_missing_bearer_token() {
        let app = build_router(test_state(
            "http://127.0.0.1:1",
            RuntimeState::Ready,
            "test-model",
        ));
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/v1/models")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn project_memory_tools_store_and_find_notes_in_the_same_project() {
        let directory = tempfile::tempdir().unwrap();
        let storage = Arc::new(
            crate::storage::Storage::new(directory.path().to_path_buf())
                .await
                .unwrap(),
        );
        let mut state = test_state("http://127.0.0.1:1", RuntimeState::Stopped, "");
        Arc::get_mut(&mut state).unwrap().storage = Some(storage);

        let store = json!({
            "params": {
                "name": "memory_store",
                "arguments": {
                    "project": "D:\\workspace\\alpha",
                    "content": "The project uses a stable local bearer token.",
                    "tags": "gateway auth"
                }
            }
        });
        call_memory_tool(&state, &store).await.unwrap();

        let search = json!({
            "params": {
                "name": "memory_search",
                "arguments": {
                    "project": "D:\\workspace\\alpha",
                    "query": "stable bearer"
                }
            }
        });
        let result = call_memory_tool(&state, &search).await.unwrap();
        assert!(result["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("stable local bearer token"));

        let other_project_search = json!({
            "params": {
                "name": "memory_search",
                "arguments": {
                    "project": "D:\\workspace\\beta",
                    "query": "stable bearer"
                }
            }
        });
        let result = call_memory_tool(&state, &other_project_search)
            .await
            .unwrap();
        assert_eq!(result["content"][0]["text"], "[]");
    }

    #[tokio::test]
    async fn mcp_endpoint_requires_bearer_auth_and_lists_memory_tools() {
        let state = test_state("http://127.0.0.1:1", RuntimeState::Stopped, "");
        let app = build_router(state);
        let request_body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#;

        let unauthorized = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/mcp")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(request_body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);

        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/mcp")
                    .header(header::AUTHORIZATION, "Bearer test-token")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(request_body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), MAX_REQUEST_BYTES)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        let names = body["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|tool| tool["name"].as_str())
            .collect::<Vec<_>>();
        assert!(names.contains(&"memory_search"));
        assert!(names.contains(&"memory_store"));
    }

    #[test]
    fn mcp_rejects_non_local_origins() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::ORIGIN,
            HeaderValue::from_static("https://example.com"),
        );
        assert!(!valid_mcp_origin(&headers));
        headers.insert(
            header::ORIGIN,
            HeaderValue::from_static("http://127.0.0.1:3000"),
        );
        assert!(valid_mcp_origin(&headers));
    }

    #[test]
    fn normalizes_leading_developer_instructions_and_adjacent_user_messages() {
        let mut messages = vec![
            json!({"role": "system", "content": "System prompt"}),
            json!({"role": "developer", "content": "Developer instruction"}),
            json!({"role": "user", "content": "First part"}),
            json!({"role": "user", "content": "Second part"}),
            json!({"role": "assistant", "content": "Answer"}),
        ];

        normalize_builtin_chat_messages(&mut messages).unwrap();

        assert_eq!(messages.len(), 3);
        assert_eq!(messages[0]["role"], "system");
        assert_eq!(
            messages[0]["content"],
            "System prompt\n\nDeveloper instruction"
        );
        assert_eq!(messages[1]["content"], "First part\n\nSecond part");
        assert_eq!(messages[2]["role"], "assistant");
    }

    #[test]
    fn preserves_tool_call_and_tool_result_messages() {
        let mut messages = vec![
            json!({"role": "user", "content": "Use a tool"}),
            json!({
                "role": "assistant",
                "tool_calls": [{"id": "call-1", "type": "function"}],
                "content": null
            }),
            json!({"role": "tool", "tool_call_id": "call-1", "content": "result"}),
            json!({"role": "assistant", "content": "Done"}),
        ];
        let original = messages.clone();

        normalize_builtin_chat_messages(&mut messages).unwrap();

        assert_eq!(messages, original);
    }

    #[test]
    fn refuses_unsafe_message_merges_and_late_system_messages() {
        let mut messages = vec![
            json!({"role": "user", "content": "First", "name": "one"}),
            json!({"role": "user", "content": "Second", "name": "two"}),
        ];
        assert!(normalize_builtin_chat_messages(&mut messages).is_err());

        let mut messages = vec![
            json!({"role": "user", "content": "Question"}),
            json!({"role": "system", "content": "Late instruction"}),
        ];
        assert!(normalize_builtin_chat_messages(&mut messages).is_err());
    }

    #[tokio::test]
    async fn gateway_root_lists_endpoints_without_exposing_credentials() {
        let app = build_router(test_state("http://127.0.0.1:1", RuntimeState::Stopped, ""));
        let response = app
            .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        let body = to_bytes(response.into_body(), MAX_REQUEST_BYTES)
            .await
            .unwrap();
        let body = std::str::from_utf8(&body).unwrap();

        assert!(body.contains("/v1/chat/completions"));
        assert!(body.contains("Bearer token required"));
        assert!(!body.contains("test-token"));
    }

    #[tokio::test]
    async fn inactive_runtime_returns_error_instead_of_placeholder_completion() {
        let app = build_router(test_state("http://127.0.0.1:1", RuntimeState::Stopped, ""));
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/chat/completions")
                    .header(header::AUTHORIZATION, "Bearer test-token")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"model":"test-model","messages":[{"role":"user","content":"hi"}]}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn cors_allows_the_tauri_ui_to_call_chat_completions() {
        let app = build_router(test_state("http://127.0.0.1:1", RuntimeState::Stopped, ""));
        let response = app
            .oneshot(
                Request::builder()
                    .method("OPTIONS")
                    .uri("/v1/chat/completions")
                    .header(header::ORIGIN, "http://tauri.localhost")
                    .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
                    .header(
                        header::ACCESS_CONTROL_REQUEST_HEADERS,
                        "authorization, content-type",
                    )
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .and_then(|value| value.to_str().ok()),
            Some("http://tauri.localhost")
        );
    }

    #[tokio::test]
    async fn chat_completion_is_forwarded_to_runtime() {
        let runtime = Router::new()
            .route(
                "/v1/chat/completions",
                post(|headers: HeaderMap| async move {
                    assert_eq!(
                        headers
                            .get(header::AUTHORIZATION)
                            .and_then(|value| value.to_str().ok()),
                        Some("Bearer test-token"),
                        "the gateway must authenticate to the built-in runtime"
                    );
                    (
                        [(header::CONTENT_TYPE, "text/event-stream")],
                        "data: {\"choices\":[]}\n\n".to_string(),
                    )
                }),
            )
            .route(
                "/v1/models",
                get(|| async { Json(json!({"object": "list", "data": []})) }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, runtime).await.unwrap();
        });
        let app = build_router(test_state(
            &format!("http://{address}"),
            RuntimeState::Ready,
            "test-model",
        ));
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/chat/completions")
                    .header(header::AUTHORIZATION, "Bearer test-token")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"model":"test-model","messages":[{"role":"user","content":"hi"}],"stream":true}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let response_body = to_bytes(response.into_body(), MAX_REQUEST_BYTES)
            .await
            .unwrap();

        assert_eq!(
            std::str::from_utf8(&response_body).unwrap(),
            "data: {\"choices\":[]}\n\n"
        );
        server.abort();
    }

    #[tokio::test]
    async fn built_in_gateway_normalizes_strict_chat_template_messages() {
        let runtime = Router::new().route(
            "/v1/chat/completions",
            post(|Json(body): Json<Value>| async move { Json(body) }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, runtime).await.unwrap();
        });
        let app = build_router(test_state(
            &format!("http://{address}"),
            RuntimeState::Ready,
            "test-model",
        ));
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/chat/completions")
                    .header(header::AUTHORIZATION, "Bearer test-token")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"model":"test-model","messages":[{"role":"system","content":"System"},{"role":"developer","content":"Developer"},{"role":"user","content":"First"},{"role":"user","content":"Second"},{"role":"assistant","content":"Answer"}]}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = to_bytes(response.into_body(), MAX_REQUEST_BYTES)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();

        assert_eq!(body["messages"].as_array().unwrap().len(), 3);
        assert_eq!(body["messages"][0]["content"], "System\n\nDeveloper");
        assert_eq!(body["messages"][1]["content"], "First\n\nSecond");
        server.abort();
    }

    #[tokio::test]
    async fn ollama_models_are_namespaced_and_chat_is_forwarded_with_original_model_id() {
        let ollama = Router::new()
            .route(
                "/api/tags",
                get(|| async { Json(json!({"models": [{"name": "qwen2.5-coder:latest"}]})) }),
            )
            .route(
                "/v1/chat/completions",
                post(
                    |Json(body): Json<Value>| async move { Json(json!({"model": body["model"]})) },
                ),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, ollama).await.unwrap();
        });
        let mut state = test_state("http://127.0.0.1:1", RuntimeState::Stopped, "");
        Arc::get_mut(&mut state)
            .expect("test state has one owner")
            .ollama_base_url = format!("http://{address}");

        let models = ollama_models(&state).await.unwrap();
        assert_eq!(
            models[0].get("id").and_then(Value::as_str),
            Some("ollama:qwen2.5-coder:latest")
        );

        let (base_url, model_id, api_key) = resolve_model(&state, "ollama:qwen2.5-coder:latest")
            .await
            .unwrap();
        assert_eq!(base_url, format!("http://{address}"));
        assert_eq!(model_id, "qwen2.5-coder:latest");
        assert!(api_key.is_none());

        let app = build_router(state);
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/chat/completions")
                    .header(header::AUTHORIZATION, "Bearer test-token")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"model":"ollama:qwen2.5-coder:latest","messages":[{"role":"user","content":"hi"}]}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = to_bytes(response.into_body(), MAX_REQUEST_BYTES)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["model"], "qwen2.5-coder:latest");
        server.abort();
    }

    #[tokio::test]
    async fn fluxaibot_active_alias_resolves_to_current_model() {
        let state = test_state(
            "http://127.0.0.1:12346",
            RuntimeState::Ready,
            "current-model",
        );
        let (base_url, model_id, api_key) =
            resolve_model(&state, ACTIVE_MODEL_ALIAS).await.unwrap();

        assert_eq!(base_url, "http://127.0.0.1:12346");
        assert_eq!(model_id, "current-model");
        assert_eq!(api_key.as_deref(), Some("test-token"));
    }

    #[tokio::test]
    async fn built_in_model_catalog_reports_the_effective_context() {
        let state = test_state("http://127.0.0.1:12346", RuntimeState::Ready, "test-model");
        *state.runtime_effective_context_tokens.write().await = Some(4096);

        let models = model_catalog(&state).await.unwrap();

        assert_eq!(models[0]["context_length"], 4096);
        assert_eq!(models[1]["context_length"], 4096);
    }

    #[tokio::test]
    async fn chat_completion_allows_runtime_response_after_default_client_timeout() {
        let runtime = Router::new().route(
            "/v1/chat/completions",
            post(|| async {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                (
                    [(header::CONTENT_TYPE, "text/event-stream")],
                    "data: {\"choices\":[]}\n\n".to_string(),
                )
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, runtime).await.unwrap();
        });
        let mut state = test_state(
            &format!("http://{address}"),
            RuntimeState::Ready,
            "test-model",
        );
        Arc::get_mut(&mut state)
            .expect("test state has one owner")
            .http_client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_millis(5))
            .build()
            .unwrap();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/chat/completions")
                    .header(header::AUTHORIZATION, "Bearer test-token")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"model":"test-model","messages":[{"role":"user","content":"hi"}],"stream":true}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        server.abort();
    }

    #[tokio::test]
    async fn chat_completion_forwards_runtime_error_details() {
        let runtime = Router::new().route(
            "/v1/chat/completions",
            post(|| async {
                (
                    StatusCode::BAD_REQUEST,
                    [(header::CONTENT_TYPE, "application/json")],
                    r#"{"error":{"message":"tool calls are unsupported"}}"#,
                )
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, runtime).await.unwrap();
        });
        let app = build_router(test_state(
            &format!("http://{address}"),
            RuntimeState::Ready,
            "test-model",
        ));
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/chat/completions")
                    .header(header::AUTHORIZATION, "Bearer test-token")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"model":"test-model","messages":[{"role":"user","content":"hi"}]}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), MAX_REQUEST_BYTES)
            .await
            .unwrap();

        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            std::str::from_utf8(&body).unwrap(),
            r#"{"error":{"message":"tool calls are unsupported"}}"#
        );
        server.abort();
    }
}
