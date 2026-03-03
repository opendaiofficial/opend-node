use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;
use serde_json::json;

use opend_core::pipeline::connect::ConnectStage;
use opend_core::pipeline::context::PipelineContext;
use opend_core::pipeline::execute::ExecuteStage;
use opend_core::pipeline::persist::PersistStage;
use opend_core::pipeline::prove::ProveStage;
use opend_core::pipeline::stage::PipelineRunner;
use opend_core::pipeline::validate::ValidateStage;
use opend_core::types::{ExecuteRequest, TaskId};

use crate::metrics;
use crate::state::AppState;

const PARSE_ERROR: i32 = -32700;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const EXECUTION_ERROR: i32 = -32000;
const NOT_FOUND_ERROR: i32 = -32001;

const DEFAULT_RECEIPT_LIMIT: usize = 100;

#[derive(Deserialize)]
struct RpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    id: serde_json::Value,
    method: String,
    #[serde(default)]
    params: serde_json::Value,
}

#[derive(Deserialize)]
struct StatusParams {
    task_id: String,
}

#[derive(Deserialize)]
struct ReceiptParams {
    task_id: String,
}

#[derive(Deserialize)]
struct CostPolicyParams {
    agent: String,
}

#[derive(Deserialize)]
struct GetReceiptsParams {
    #[serde(default = "default_receipt_status")]
    status: String,
    #[serde(default)]
    limit: Option<usize>,
}

fn default_receipt_status() -> String {
    "unanchored".into()
}

#[derive(Deserialize)]
struct MarkAnchoredParams {
    task_ids: Vec<String>,
    #[serde(default)]
    batch_id: u64,
}

fn rpc_ok(id: serde_json::Value, result: serde_json::Value) -> Json<serde_json::Value> {
    Json(json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    }))
}

fn rpc_err(id: serde_json::Value, code: i32, message: &str) -> Json<serde_json::Value> {
    Json(json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message },
    }))
}

/// Main JSON-RPC dispatch handler.
pub async fn rpc_handler(
    State(state): State<AppState>,
    Json(body): Json<serde_json::Value>,
) -> impl IntoResponse {
    let req: RpcRequest = match serde_json::from_value(body) {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                rpc_err(
                    serde_json::Value::Null,
                    PARSE_ERROR,
                    &format!("Parse error: {e}"),
                ),
            )
        }
    };

    metrics::record_request(&req.method);
    let start = std::time::Instant::now();

    let result = match req.method.as_str() {
        "opend_execute" => handle_execute(state, req.id, req.params).await,
        "opend_status" => handle_status(state, req.id, req.params).await,
        "opend_receipt" => handle_receipt(state, req.id, req.params).await,
        "opend_nodeInfo" => handle_node_info(state, req.id).await,
        "opend_costPolicy" => handle_cost_policy(state, req.id, req.params).await,
        "opend_capabilities" => handle_capabilities(state, req.id).await,
        "opend_getReceipts" => handle_get_receipts(state, req.id, req.params).await,
        "opend_markAnchored" => handle_mark_anchored(state, req.id, req.params).await,
        "opend_cancelTask" => handle_cancel_task(state, req.id, req.params).await,
        "opend_freezeAgent" => handle_freeze_agent(state, req.id, req.params).await,
        "opend_halt" => handle_halt(state, req.id).await,
        "opend_resume" => handle_resume(state, req.id).await,
        _ => (
            StatusCode::OK,
            rpc_err(
                req.id,
                METHOD_NOT_FOUND,
                &format!("Method not found: {}", req.method),
            ),
        ),
    };

    metrics::record_request_duration(&req.method, start.elapsed().as_millis() as u64);
    result
}

/// Execute an AI task through the full pipeline and return a signed receipt.
async fn handle_execute(
    state: AppState,
    id: serde_json::Value,
    params: serde_json::Value,
) -> (StatusCode, Json<serde_json::Value>) {
    let request: ExecuteRequest = match serde_json::from_value(params) {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                rpc_err(id, INVALID_PARAMS, &format!("Invalid params: {e}")),
            )
        }
    };

    if let Some(key) = &request.idempotency_key {
        if let Some(cached) = check_idempotency(&state, key).await {
            return (StatusCode::OK, rpc_ok(id, cached));
        }
    }

    let cb = state
        .scheduler
        .get_or_create_breaker(&request.provider.provider_type);
    if !cb.is_available() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            rpc_err(
                id,
                EXECUTION_ERROR,
                &format!(
                    "Circuit breaker open for provider '{}'",
                    request.provider.provider_type
                ),
            ),
        );
    }

    let sem = state.scheduler.concurrency_semaphore();
    let _permit = match sem.try_acquire() {
        Ok(p) => p,
        Err(_) => {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                rpc_err(id, EXECUTION_ERROR, "Node at capacity, try again later"),
            );
        }
    };

    let task_id = TaskId::new([0u8; 32]);
    let mut ctx = PipelineContext::new(request, task_id);

    let pipeline = PipelineRunner::new(vec![
        Box::new(ValidateStage::new((*state.agents).clone())),
        Box::new(ConnectStage::new(
            state.tool_pool.clone(),
            state.observer.clone(),
        )),
        Box::new(ExecuteStage),
        Box::new(ProveStage::new(state.identity.clone())),
        Box::new(PersistStage::new(state.receipt_store.clone())),
    ]);

    match pipeline.run(&mut ctx).await {
        Ok(()) => {
            cb.record_success();
            match ctx.receipt.as_ref() {
                Some(receipt) => {
                    metrics::record_execution_complete(&ctx.request.agent);
                    (
                        StatusCode::OK,
                        rpc_ok(
                            id,
                            json!({
                                "task_id": ctx.task_id.to_hex(),
                                "result": ctx.result,
                                "receipt_hash": receipt.receipt_hash.iter().map(|b| format!("{b:02x}")).collect::<String>(),
                            }),
                        ),
                    )
                }
                None => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    rpc_err(
                        id,
                        EXECUTION_ERROR,
                        "Pipeline completed but no receipt produced",
                    ),
                ),
            }
        }
        Err(e) => {
            cb.record_failure();
            metrics::record_execution_failed(&ctx.request.agent);
            tracing::error!(error = %e, "Execution pipeline failed");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                rpc_err(id, EXECUTION_ERROR, &format!("Execution failed: {e}")),
            )
        }
    }
}

async fn handle_status(
    state: AppState,
    id: serde_json::Value,
    params: serde_json::Value,
) -> (StatusCode, Json<serde_json::Value>) {
    let p: StatusParams = match serde_json::from_value(params) {
        Ok(p) => p,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                rpc_err(id, INVALID_PARAMS, &format!("Invalid params: {e}")),
            )
        }
    };

    let task_id = match parse_task_id(&p.task_id) {
        Some(t) => t,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                rpc_err(id, INVALID_PARAMS, "Invalid task_id hex"),
            )
        }
    };

    match state.receipt_store.get(&task_id).await {
        Ok(Some(_)) => (StatusCode::OK, rpc_ok(id, json!({ "status": "completed" }))),
        Ok(None) => (StatusCode::OK, rpc_ok(id, json!({ "status": "not_found" }))),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            rpc_err(id, EXECUTION_ERROR, &e.to_string()),
        ),
    }
}

async fn handle_receipt(
    state: AppState,
    id: serde_json::Value,
    params: serde_json::Value,
) -> (StatusCode, Json<serde_json::Value>) {
    let p: ReceiptParams = match serde_json::from_value(params) {
        Ok(p) => p,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                rpc_err(id, INVALID_PARAMS, &format!("Invalid params: {e}")),
            )
        }
    };

    let task_id = match parse_task_id(&p.task_id) {
        Some(t) => t,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                rpc_err(id, INVALID_PARAMS, "Invalid task_id hex"),
            )
        }
    };

    match state.receipt_store.get(&task_id).await {
        Ok(Some(receipt)) => {
            let json = serde_json::to_value(&receipt).unwrap_or(json!(null));
            (StatusCode::OK, rpc_ok(id, json))
        }
        Ok(None) => (
            StatusCode::NOT_FOUND,
            rpc_err(id, NOT_FOUND_ERROR, "Receipt not found"),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            rpc_err(id, EXECUTION_ERROR, &e.to_string()),
        ),
    }
}

async fn handle_node_info(
    state: AppState,
    id: serde_json::Value,
) -> (StatusCode, Json<serde_json::Value>) {
    let agents: Vec<&str> = state.agents.keys().map(|s| s.as_str()).collect();
    (
        StatusCode::OK,
        rpc_ok(
            id,
            json!({
                "node_id": state.identity.node_id_hex(),
                "version": env!("CARGO_PKG_VERSION"),
                "agents": agents,
                "queue_depth": state.scheduler.queue_depth(),
            }),
        ),
    )
}

/// REST health endpoint.
pub async fn health(State(state): State<AppState>) -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
        "load": {
            "queue_depth": state.scheduler.queue_depth(),
            "max_workers": state.config.node.max_workers,
        }
    }))
}

/// REST info endpoint.
pub async fn info(State(state): State<AppState>) -> impl IntoResponse {
    let agents: Vec<&str> = state.agents.keys().map(|s| s.as_str()).collect();
    Json(json!({
        "node_id": state.identity.node_id_hex(),
        "version": env!("CARGO_PKG_VERSION"),
        "agents": agents,
        "load": {
            "queue_depth": state.scheduler.queue_depth(),
            "max_workers": state.config.node.max_workers,
        }
    }))
}

/// Prometheus metrics endpoint.
pub async fn metrics_handler(State(state): State<AppState>) -> impl IntoResponse {
    metrics::set_queue_depth(state.scheduler.queue_depth());
    if let Some(handle) = &state.prometheus_handle {
        (StatusCode::OK, handle.render())
    } else {
        (
            StatusCode::OK,
            "# opend node metrics (prometheus not installed)\n".to_string(),
        )
    }
}

/// SSE endpoint for real-time execution events.
///
/// dApps subscribe to this to receive state_change, tool_call, iteration,
/// and complete events for tasks they submitted.
pub async fn subscribe_events(State(state): State<AppState>) -> impl IntoResponse {
    use axum::response::sse::Event;

    let mut rx = state.event_bus.subscribe();

    let stream = async_stream::stream! {
        loop {
            match rx.recv().await {
                Ok(event) => {
                    if let Ok(json) = serde_json::to_string(&event) {
                        yield Ok::<_, std::convert::Infallible>(
                            Event::default().data(json)
                        );
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                    let msg = format!("{{\"warning\":\"missed {} events\"}}", n);
                    yield Ok(Event::default().data(msg));
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                    break;
                }
            }
        }
    };

    axum::response::Sse::new(stream).keep_alive(axum::response::sse::KeepAlive::default())
}

async fn handle_cost_policy(
    state: AppState,
    id: serde_json::Value,
    params: serde_json::Value,
) -> (StatusCode, Json<serde_json::Value>) {
    let p: CostPolicyParams = match serde_json::from_value(params) {
        Ok(p) => p,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                rpc_err(id, INVALID_PARAMS, &format!("Invalid params: {e}")),
            )
        }
    };

    let agent = match state.agents.get(&p.agent) {
        Some(a) => a,
        None => {
            return (
                StatusCode::OK,
                rpc_err(
                    id,
                    NOT_FOUND_ERROR,
                    &format!("Agent not found: {}", p.agent),
                ),
            )
        }
    };

    let tool_types: Vec<&str> = agent
        .tools
        .iter()
        .map(|t| match t {
            opend_core::config::ToolConfig::Mcp { .. } => "mcp",
            opend_core::config::ToolConfig::Http { .. } => "http",
            opend_core::config::ToolConfig::Wasm { .. } => "wasm",
        })
        .collect();

    (
        StatusCode::OK,
        rpc_ok(
            id,
            json!({
                "agent": p.agent,
                "policy": {
                    "max_llm_calls": agent.policy.max_llm_calls,
                    "max_tool_calls": agent.policy.max_tool_calls,
                    "timeout_secs": agent.policy.timeout_secs,
                },
                "allowed_providers": agent.allowed_providers,
                "tool_types": tool_types,
            }),
        ),
    )
}

/// Returns capabilities of all agents on this node.
async fn handle_capabilities(
    state: AppState,
    id: serde_json::Value,
) -> (StatusCode, Json<serde_json::Value>) {
    let mut agents_map = serde_json::Map::new();
    for (name, profile) in state.agents.iter() {
        let tool_types: Vec<&str> = profile
            .tools
            .iter()
            .map(|t| match t {
                opend_core::config::ToolConfig::Mcp { .. } => "mcp",
                opend_core::config::ToolConfig::Http { .. } => "http",
                opend_core::config::ToolConfig::Wasm { .. } => "wasm",
            })
            .collect();

        agents_map.insert(
            name.clone(),
            json!({
                "allowed_providers": profile.allowed_providers,
                "tool_types": tool_types,
                "policy": {
                    "max_llm_calls": profile.policy.max_llm_calls,
                    "max_tool_calls": profile.policy.max_tool_calls,
                    "timeout_secs": profile.policy.timeout_secs,
                }
            }),
        );
    }

    (
        StatusCode::OK,
        rpc_ok(
            id,
            json!({
                "node_id": state.identity.node_id_hex(),
                "version": env!("CARGO_PKG_VERSION"),
                "agents": agents_map,
                "capacity": {
                    "max_workers": state.config.node.max_workers,
                    "current_queue_depth": state.scheduler.queue_depth(),
                    "max_queue_depth": state.config.scheduler.max_queue_depth,
                }
            }),
        ),
    )
}

/// Returns unanchored receipts for the batch aggregator (Layer 1).
async fn handle_get_receipts(
    state: AppState,
    id: serde_json::Value,
    params: serde_json::Value,
) -> (StatusCode, Json<serde_json::Value>) {
    let p: GetReceiptsParams = match serde_json::from_value(params) {
        Ok(p) => p,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                rpc_err(id, INVALID_PARAMS, &format!("Invalid params: {e}")),
            )
        }
    };

    let limit = p.limit.unwrap_or(DEFAULT_RECEIPT_LIMIT);

    let receipts = match p.status.as_str() {
        "unanchored" | _ => state.receipt_store.get_unanchored(limit).await,
    };

    match receipts {
        Ok(list) => {
            let json_list: Vec<serde_json::Value> = list
                .iter()
                .filter_map(|r| serde_json::to_value(r).ok())
                .collect();
            (
                StatusCode::OK,
                rpc_ok(
                    id,
                    json!({
                        "receipts": json_list,
                        "count": json_list.len(),
                    }),
                ),
            )
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            rpc_err(id, EXECUTION_ERROR, &e.to_string()),
        ),
    }
}

/// Mark receipts as anchored (called by batch aggregator after L1 submission).
async fn handle_mark_anchored(
    state: AppState,
    id: serde_json::Value,
    params: serde_json::Value,
) -> (StatusCode, Json<serde_json::Value>) {
    let p: MarkAnchoredParams = match serde_json::from_value(params) {
        Ok(p) => p,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                rpc_err(id, INVALID_PARAMS, &format!("Invalid params: {e}")),
            )
        }
    };

    let mut task_ids = Vec::new();
    for raw in &p.task_ids {
        match parse_task_id(raw) {
            Some(tid) => task_ids.push(tid),
            None => {
                return (
                    StatusCode::BAD_REQUEST,
                    rpc_err(id, INVALID_PARAMS, "Invalid task_id in array"),
                )
            }
        }
    }

    match state
        .receipt_store
        .mark_anchored(&task_ids, p.batch_id)
        .await
    {
        Ok(()) => (
            StatusCode::OK,
            rpc_ok(
                id,
                json!({
                    "anchored": task_ids.len(),
                    "batch_id": p.batch_id,
                }),
            ),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            rpc_err(id, EXECUTION_ERROR, &e.to_string()),
        ),
    }
}

async fn check_idempotency(state: &AppState, key: &str) -> Option<serde_json::Value> {
    use sha3::{Digest, Keccak256};
    let hash: [u8; 32] = Keccak256::digest(key.as_bytes()).into();
    let task_id = TaskId::new(hash);
    if let Ok(Some(receipt)) = state.receipt_store.get(&task_id).await {
        let json = serde_json::to_value(&receipt).unwrap_or(json!(null));
        return Some(json!({
            "task_id": task_id.to_hex(),
            "cached": true,
            "receipt": json,
        }));
    }
    None
}

fn parse_task_id(hex: &str) -> Option<TaskId> {
    let hex = hex.strip_prefix("0x").unwrap_or(hex);
    if hex.len() != 64 {
        return None;
    }
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .filter_map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
        .collect();
    if bytes.len() != 32 {
        return None;
    }
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&bytes);
    Some(TaskId::new(arr))
}

#[derive(Deserialize)]
struct CancelTaskParams {
    task_id: String,
}

#[derive(Deserialize)]
struct FreezeAgentParams {
    agent: String,
}

async fn handle_cancel_task(
    state: AppState,
    id: serde_json::Value,
    params: serde_json::Value,
) -> (StatusCode, Json<serde_json::Value>) {
    let p: CancelTaskParams = match serde_json::from_value(params) {
        Ok(p) => p,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                rpc_err(id, INVALID_PARAMS, &format!("Invalid params: {e}")),
            )
        }
    };
    let task_id = match parse_task_id(&p.task_id) {
        Some(t) => t,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                rpc_err(id, INVALID_PARAMS, "Invalid task_id hex"),
            )
        }
    };
    state.scheduler.cancel_task(task_id.as_bytes());
    tracing::warn!(task_id = %task_id, "Task cancelled via admin RPC");
    (
        StatusCode::OK,
        rpc_ok(id, json!({ "cancelled": p.task_id })),
    )
}

async fn handle_freeze_agent(
    state: AppState,
    id: serde_json::Value,
    params: serde_json::Value,
) -> (StatusCode, Json<serde_json::Value>) {
    let p: FreezeAgentParams = match serde_json::from_value(params) {
        Ok(p) => p,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                rpc_err(id, INVALID_PARAMS, &format!("Invalid params: {e}")),
            )
        }
    };
    state.scheduler.freeze_agent(&p.agent);
    tracing::warn!(agent = %p.agent, "Agent frozen via admin RPC");
    (StatusCode::OK, rpc_ok(id, json!({ "frozen": p.agent })))
}

async fn handle_halt(
    state: AppState,
    id: serde_json::Value,
) -> (StatusCode, Json<serde_json::Value>) {
    state.scheduler.halt();
    tracing::warn!("Node HALTED via admin RPC");
    (StatusCode::OK, rpc_ok(id, json!({ "halted": true })))
}

async fn handle_resume(
    state: AppState,
    id: serde_json::Value,
) -> (StatusCode, Json<serde_json::Value>) {
    state.scheduler.resume();
    tracing::info!("Node resumed via admin RPC");
    (StatusCode::OK, rpc_ok(id, json!({ "halted": false })))
}
