use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::response::IntoResponse;
use axum::Json;
use axum::Router;
use serde_json::json;
use tower::ServiceExt;

use opend_core::config::*;
use opend_core::identity::NodeIdentity;
use opend_core::pipeline::connect::ConnectStage;
use opend_core::pipeline::context::PipelineContext;
use opend_core::pipeline::persist::PersistStage;
use opend_core::pipeline::prove::ProveStage;
use opend_core::pipeline::stage::Stage;
use opend_core::pipeline::validate::ValidateStage;
use opend_core::pool::ToolPool;
use opend_core::scheduler::TaskScheduler;
use opend_core::store::receipt_store::{MemoryReceiptStore, ReceiptStore};
use opend_core::store::memory_store::MemoryStore;
use opend_core::types::{ExecuteRequest, ProviderSpec, TaskId};
use opend_engine::observability::NoopObserver;
use opend_rpc::server::RpcServer;
use opend_rpc::state::AppState;

fn test_identity() -> NodeIdentity {
    let key = k256::ecdsa::SigningKey::random(&mut rand::thread_rng());
    NodeIdentity::from_signing_key(key)
}

fn test_agents() -> HashMap<String, AgentProfile> {
    let mut agents = HashMap::new();
    agents.insert(
        "test-agent".to_string(),
        AgentProfile {
            tools: vec![],
            allowed_providers: vec!["openai".to_string()],
            policy: PolicyConfig::default(),
            memory: Default::default(),
        },
    );
    agents
}

fn test_state() -> AppState {
    let identity = test_identity();
    let agents = test_agents();
    let config = NodeConfig {
        node: NodeSection {
            key_file: "/tmp/test.key".into(),
            max_workers: 4,
            name: None,
            router_url: None,
            public_url: None,
            allowed_providers: Vec::new(),
            max_policy: PolicyConfig::default(),
        },
        rpc: RpcSection {
            host: "127.0.0.1".into(),
            port: 0,
            tls: None,
            rate_limit: RateLimitConfig::default(),
        },
        agents: agents.clone(),
        scheduler: SchedulerSection::default(),
        security: SecuritySection::default(),
        storage: StorageSection::default(),
        skills: SkillsConfig::default(),
    };

    AppState {
        identity: Arc::new(identity),
        agents: Arc::new(agents),
        receipt_store: Arc::new(MemoryReceiptStore::new()),
        memory_store: None,
        scheduler: Arc::new(TaskScheduler::new(
            100,
            4,
            CircuitBreakerConfig::default(),
        )),
        tool_pool: Arc::new(ToolPool::new()),
        observer: Arc::new(NoopObserver),
        config: Arc::new(config),
        prometheus_handle: None,
        event_bus: Arc::new(tokio::sync::broadcast::channel(64).0),
        gossip: None,
        skill_index: Arc::new(parking_lot::RwLock::new(
            opend_core::skill::SkillIndex::scan(&[], &std::collections::HashMap::new()),
        )),
    }
}

async fn response_json(response: axum::http::Response<Body>) -> serde_json::Value {
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

/// Integration test: full pipeline with mock provider -> receipt produced and persisted.
#[tokio::test]
async fn pipeline_produces_receipt() {
    let identity = Arc::new(test_identity());
    let agents = test_agents();
    let store = Arc::new(MemoryReceiptStore::new());

    let request = ExecuteRequest {
        agent: "test-agent".into(),
        intent: "Say hello".into(),
        inputs: json!({"name": "world"}),
        provider: ProviderSpec {
            provider_type: "openai".into(),
            model: "gpt-4o".into(),
            api_key: "sk-test-key".into(),
            base_url: None,
        },
        idempotency_key: None,
        memory_key: None,
        memory_signature: None,
        memory_owner_pubkey: None,
        tools: None,
        policy: None,
        memory: None,
        temperature: None,
        system_prompt: None,
        skills: None,
    };

    let task_id = TaskId::new([0u8; 32]);
    let mut ctx = PipelineContext::new(request, task_id);

    // Run validate and connect
    let validate = ValidateStage::new(agents, NodeSection {
        key_file: "/tmp/test.key".into(),
        max_workers: 4,
        name: None,
        router_url: None,
        public_url: None,
        allowed_providers: vec!["openai".into()],
        max_policy: PolicyConfig::default(),
    });
    validate.execute(&mut ctx).await.unwrap();

    let connect = ConnectStage::new(Arc::new(ToolPool::new()), Arc::new(NoopObserver));
    connect.execute(&mut ctx).await.unwrap();

    // Inject mock execution result
    ctx.result = Some(json!({
        "text": "Task completed successfully",
        "iterations": 1,
        "total_llm_calls": 1,
        "total_tool_calls": 0,
    }));

    // Run prove and persist
    let prove = ProveStage::new(identity.clone());
    prove.execute(&mut ctx).await.unwrap();

    let persist = PersistStage::new(store.clone());
    persist.execute(&mut ctx).await.unwrap();

    // Verify receipt
    assert!(ctx.receipt.is_some());
    let receipt = ctx.receipt.as_ref().unwrap();
    assert_eq!(receipt.receipt.version, 1);
    assert_ne!(receipt.receipt_hash, [0u8; 32]);

    // Verify persistence
    let stored = store.get(&ctx.task_id).await.unwrap();
    assert!(stored.is_some());
    assert_eq!(stored.unwrap().receipt_hash, receipt.receipt_hash);
}

/// E2E RPC test: HTTP POST -> receive response -> query status and receipt.
#[tokio::test]
async fn e2e_rpc_lifecycle() {
    let state = test_state();
    let server = RpcServer::new("127.0.0.1", 0, state);
    let router = server.test_router();

    // 1. Health check
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = response_json(resp).await;
    assert_eq!(json["status"], "ok");

    // 2. Node info via RPC
    let body = json!({"jsonrpc":"2.0","id":1,"method":"opend_nodeInfo","params":{}});
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/rpc")
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_vec(&body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    let json = response_json(resp).await;
    assert!(json["result"]["node_id"].is_string());

    // 3. Cost policy
    let body =
        json!({"jsonrpc":"2.0","id":2,"method":"opend_costPolicy","params":{"agent":"test-agent"}});
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/rpc")
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_vec(&body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    let json = response_json(resp).await;
    assert!(json["result"]["max_policy"]["max_llm_calls"].is_number());
    assert!(json["result"]["allowed_providers"].is_array());

    // 4. Status of non-existent task
    let body = json!({"jsonrpc":"2.0","id":3,"method":"opend_status","params":{"task_id":"0000000000000000000000000000000000000000000000000000000000000001"}});
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/rpc")
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_vec(&body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    let json = response_json(resp).await;
    assert_eq!(json["result"]["status"], "not_found");

    // 5. Unknown method returns error
    let body = json!({"jsonrpc":"2.0","id":4,"method":"foo","params":{}});
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/rpc")
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_vec(&body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    let json = response_json(resp).await;
    assert!(json["error"]["message"]
        .as_str()
        .unwrap()
        .contains("not found"));
}

/// Receipt store operations through the trait.
#[tokio::test]
async fn receipt_store_lifecycle() {
    use opend_core::types::*;

    let store = MemoryReceiptStore::new();
    let receipt = SignedReceipt {
        receipt: ExecutionReceipt {
            version: 1,
            task_id: [42u8; 32],
            task_spec_hash: [1u8; 32],
            policy_hash: [2u8; 32],
            result_hash: [3u8; 32],
            trace_root: [4u8; 32],
            trace_count: 1,
            cost_attestation: CostAttestation {
                total_llm_input_tokens: 100,
                total_llm_output_tokens: 50,
                total_tool_calls: 1,
                total_compute_ms: 500,
                total_cost_microdollars: 1000,
                model_costs: vec![],
                provider_evidence_hash: [5u8; 32],
            },
            started_at: 1000,
            finished_at: 2000,
            node_id: [6u8; 20],
            receipt_seq: 0,
            prev_receipt_hash: [0u8; 32],
        },
        receipt_hash: [7u8; 32],
        node_sig: [8u8; 65],
    };

    let tid = TaskId::new([42u8; 32]);

    // Insert
    store.insert(&receipt, &[]).await.unwrap();

    // Get
    let loaded = store.get(&tid).await.unwrap().unwrap();
    assert_eq!(loaded.receipt.task_id, [42u8; 32]);

    // Get unanchored
    let unanchored = store.get_unanchored(10).await.unwrap();
    assert_eq!(unanchored.len(), 1);

    // Delete
    store.delete(&tid).await.unwrap();
    assert!(store.get(&tid).await.unwrap().is_none());
}

/// Full E2E: spin up a mock LLM server, send opend_execute, verify receipt.
#[tokio::test]
async fn e2e_execute_with_mock_llm() {
    use axum::routing::post as axum_post;

    async fn mock_chat_completions(Json(body): Json<serde_json::Value>) -> impl IntoResponse {
        let _model = body["model"].as_str().unwrap_or("test-model");
        Json(json!({
            "id": "chatcmpl-test",
            "object": "chat.completion",
            "choices": [{
                "index": 0,
                "message": {
                    "role": "assistant",
                    "content": "Hello! Task completed successfully."
                },
                "finish_reason": "stop"
            }],
            "usage": {
                "prompt_tokens": 50,
                "completion_tokens": 10,
                "total_tokens": 60
            }
        }))
    }

    let mock_router = Router::new().route("/v1/chat/completions", axum_post(mock_chat_completions));
    let mock_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_addr = mock_listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(mock_listener, mock_router).await.unwrap();
    });

    let base_url = format!("http://{}/v1", mock_addr);

    let state = test_state();
    let server = RpcServer::new("127.0.0.1", 0, state);
    let router = server.test_router();

    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "opend_execute",
        "params": {
            "agent": "test-agent",
            "intent": "Say hello",
            "inputs": {"name": "world"},
            "provider": {
                "provider_type": "openai",
                "model": "gpt-4o-mini",
                "api_key": "sk-test-mock-key",
                "base_url": base_url
            }
        }
    });

    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/rpc")
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_vec(&body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let result = response_json(resp).await;

    assert!(
        result["result"].is_object(),
        "Expected result object, got: {result}"
    );
    assert!(result["result"]["task_id"].is_string());
    assert!(result["result"]["receipt_hash"].is_string());

    let task_id = result["result"]["task_id"].as_str().unwrap();

    let status_body = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "opend_status",
        "params": {"task_id": task_id}
    });
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/rpc")
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_vec(&status_body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status_json = response_json(resp).await;
    assert_eq!(status_json["result"]["status"], "completed");

    let receipt_body = json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "opend_receipt",
        "params": {"task_id": task_id}
    });
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/rpc")
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_vec(&receipt_body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    let receipt_json = response_json(resp).await;
    assert!(
        receipt_json["result"].is_object(),
        "Expected receipt result, got: {receipt_json}"
    );
    assert!(
        receipt_json["result"]["receipt"]["version"].is_number(),
        "Receipt missing version: {receipt_json}"
    );
    assert!(
        receipt_json["result"]["receipt_hash"].is_string(),
        "Receipt missing hash: {receipt_json}"
    );
    assert!(
        receipt_json["result"]["node_sig"].is_string(),
        "Receipt missing signature: {receipt_json}"
    );
}

/// E2E: Inline execution -- dApp sends tools/policy/memory directly, no config match needed.
#[tokio::test]
async fn e2e_inline_execution() {
    use axum::routing::post as axum_post;

    async fn mock_chat(Json(_body): Json<serde_json::Value>) -> impl IntoResponse {
        Json(json!({
            "id": "chatcmpl-inline",
            "object": "chat.completion",
            "choices": [{
                "index": 0,
                "message": {"role": "assistant", "content": "Inline agent done."},
                "finish_reason": "stop"
            }],
            "usage": {"prompt_tokens": 20, "completion_tokens": 5, "total_tokens": 25}
        }))
    }

    let mock_router = Router::new().route("/v1/chat/completions", axum_post(mock_chat));
    let mock_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_addr = mock_listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(mock_listener, mock_router).await.unwrap() });

    let state = test_state();
    let server = RpcServer::new("127.0.0.1", 0, state);
    let router = server.test_router();

    let body = json!({
        "jsonrpc": "2.0", "id": 1,
        "method": "opend_execute",
        "params": {
            "agent": "dynamic-agent",
            "intent": "Do inline task",
            "inputs": {},
            "provider": {
                "provider_type": "openai",
                "model": "gpt-4o-mini",
                "api_key": "sk-test-inline-key",
                "base_url": format!("http://{}/v1", mock_addr)
            },
            "policy": {"max_llm_calls": 5, "max_tool_calls": 10, "timeout_secs": 30}
        }
    });

    let resp = router.oneshot(
        Request::builder().method("POST").uri("/rpc")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&body).unwrap())).unwrap(),
    ).await.unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let result = response_json(resp).await;
    assert!(result["result"]["task_id"].is_string(), "Expected task_id: {result}");
    assert!(result["result"]["receipt_hash"].is_string(), "Expected receipt_hash: {result}");
}

/// E2E: Policy ceiling enforcement -- node ceiling caps request policy.
#[tokio::test]
async fn e2e_policy_ceiling_enforcement() {
    use axum::routing::post as axum_post;
    use std::sync::atomic::{AtomicU32, Ordering};

    let llm_call_count = Arc::new(AtomicU32::new(0));
    let counter = llm_call_count.clone();

    let mock_router = Router::new().route("/v1/chat/completions", axum_post(move |Json(_body): Json<serde_json::Value>| {
        let c = counter.clone();
        async move {
            c.fetch_add(1, Ordering::SeqCst);
            Json(json!({
                "id": "chatcmpl-ceiling",
                "object": "chat.completion",
                "choices": [{"index": 0, "message": {"role": "assistant", "content": "Done."}, "finish_reason": "stop"}],
                "usage": {"prompt_tokens": 10, "completion_tokens": 5}
            }))
        }
    }));
    let mock_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_addr = mock_listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(mock_listener, mock_router).await.unwrap() });

    let mut state = test_state();
    let mut config = (*state.config).clone();
    config.node.max_policy.max_llm_calls = 2;
    state.config = Arc::new(config);
    let server = RpcServer::new("127.0.0.1", 0, state);
    let router = server.test_router();

    let body = json!({
        "jsonrpc": "2.0", "id": 1,
        "method": "opend_execute",
        "params": {
            "agent": "ceiling-test",
            "intent": "Do task",
            "inputs": {},
            "provider": {
                "provider_type": "openai",
                "model": "gpt-4o-mini",
                "api_key": "sk-test-ceiling-key",
                "base_url": format!("http://{}/v1", mock_addr)
            },
            "policy": {"max_llm_calls": 100, "max_tool_calls": 200, "timeout_secs": 600}
        }
    });

    let resp = router.oneshot(
        Request::builder().method("POST").uri("/rpc")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&body).unwrap())).unwrap(),
    ).await.unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let result = response_json(resp).await;
    assert!(result["result"]["task_id"].is_string(), "Expected success: {result}");
    let calls = llm_call_count.load(Ordering::SeqCst);
    assert!(calls <= 2, "LLM calls should be capped at 2, got {calls}");
}

/// E2E: Provider not allowed -- rejected before execution.
#[tokio::test]
async fn e2e_provider_not_allowed() {
    let mut state = test_state();
    let mut config = (*state.config).clone();
    config.node.allowed_providers = vec!["openai".into()];
    state.config = Arc::new(config);
    let server = RpcServer::new("127.0.0.1", 0, state);
    let router = server.test_router();

    let body = json!({
        "jsonrpc": "2.0", "id": 1,
        "method": "opend_execute",
        "params": {
            "agent": "test-agent",
            "intent": "Do task",
            "inputs": {},
            "provider": {
                "provider_type": "anthropic",
                "model": "claude-3",
                "api_key": "sk-test-anthro-key"
            }
        }
    });

    let resp = router.oneshot(
        Request::builder().method("POST").uri("/rpc")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&body).unwrap())).unwrap(),
    ).await.unwrap();

    let result = response_json(resp).await;
    assert!(result["error"].is_object(), "Expected error: {result}");
    let msg = result["error"]["message"].as_str().unwrap_or("");
    assert!(msg.contains("Provider not allowed"), "Expected provider not allowed error: {msg}");
}

/// E2E: Halt stops new tasks, resume allows them.
#[tokio::test]
async fn e2e_halt_stops_new_tasks() {
    use axum::routing::post as axum_post;

    async fn mock_chat(Json(_body): Json<serde_json::Value>) -> impl IntoResponse {
        Json(json!({
            "id": "chatcmpl-halt",
            "object": "chat.completion",
            "choices": [{"index": 0, "message": {"role": "assistant", "content": "OK"}, "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 10, "completion_tokens": 5}
        }))
    }

    let mock_router = Router::new().route("/v1/chat/completions", axum_post(mock_chat));
    let mock_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_addr = mock_listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(mock_listener, mock_router).await.unwrap() });

    let state = test_state();
    let server = RpcServer::new("127.0.0.1", 0, state);
    let router = server.test_router();

    // Halt the node
    let halt_body = json!({"jsonrpc":"2.0","id":1,"method":"opend_halt","params":{}});
    let resp = router.clone().oneshot(
        Request::builder().method("POST").uri("/rpc")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&halt_body).unwrap())).unwrap(),
    ).await.unwrap();
    let j = response_json(resp).await;
    assert!(j["result"].is_object(), "Halt should succeed: {j}");

    // Try to execute -- should be rejected
    let exec_body = json!({
        "jsonrpc":"2.0","id":2,"method":"opend_execute",
        "params": {
            "agent": "test-agent", "intent": "task", "inputs": {},
            "provider": {"provider_type":"openai","model":"gpt-4o","api_key":"sk-test","base_url":format!("http://{}/v1", mock_addr)}
        }
    });
    let resp = router.clone().oneshot(
        Request::builder().method("POST").uri("/rpc")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&exec_body).unwrap())).unwrap(),
    ).await.unwrap();
    let j = response_json(resp).await;
    assert!(j["error"].is_object(), "Should reject while halted: {j}");
    assert!(j["error"]["message"].as_str().unwrap_or("").contains("halted"));

    // Resume the node
    let resume_body = json!({"jsonrpc":"2.0","id":3,"method":"opend_resume","params":{}});
    let resp = router.clone().oneshot(
        Request::builder().method("POST").uri("/rpc")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&resume_body).unwrap())).unwrap(),
    ).await.unwrap();
    let j = response_json(resp).await;
    assert!(j["result"].is_object(), "Resume should succeed: {j}");

    // Execute should succeed now
    let resp = router.clone().oneshot(
        Request::builder().method("POST").uri("/rpc")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&exec_body).unwrap())).unwrap(),
    ).await.unwrap();
    let j = response_json(resp).await;
    assert!(j["result"]["task_id"].is_string(), "Execution should succeed after resume: {j}");
}

/// E2E: Full receipt verification -- hash and signature integrity.
#[tokio::test]
async fn e2e_full_receipt_verification() {
    use axum::routing::post as axum_post;

    async fn mock_chat(Json(_body): Json<serde_json::Value>) -> impl IntoResponse {
        Json(json!({
            "id": "chatcmpl-verify",
            "object": "chat.completion",
            "choices": [{"index": 0, "message": {"role": "assistant", "content": "Verified task."}, "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 30, "completion_tokens": 8}
        }))
    }

    let mock_router = Router::new().route("/v1/chat/completions", axum_post(mock_chat));
    let mock_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_addr = mock_listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(mock_listener, mock_router).await.unwrap() });

    let state = test_state();
    let node_id_hex = state.identity.node_id_hex();
    let server = RpcServer::new("127.0.0.1", 0, state);
    let router = server.test_router();

    let body = json!({
        "jsonrpc": "2.0", "id": 1,
        "method": "opend_execute",
        "params": {
            "agent": "test-agent",
            "intent": "Verify receipt",
            "inputs": {"data": "test"},
            "provider": {
                "provider_type": "openai",
                "model": "gpt-4o-mini",
                "api_key": "sk-test-verify-key",
                "base_url": format!("http://{}/v1", mock_addr)
            }
        }
    });

    let resp = router.clone().oneshot(
        Request::builder().method("POST").uri("/rpc")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&body).unwrap())).unwrap(),
    ).await.unwrap();

    let result = response_json(resp).await;
    let task_id = result["result"]["task_id"].as_str().unwrap();

    // Fetch receipt
    let receipt_body = json!({"jsonrpc":"2.0","id":2,"method":"opend_receipt","params":{"task_id": task_id}});
    let resp = router.oneshot(
        Request::builder().method("POST").uri("/rpc")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&receipt_body).unwrap())).unwrap(),
    ).await.unwrap();
    let receipt_json = response_json(resp).await;
    let r = &receipt_json["result"];

    assert!(r["receipt"]["version"].as_u64().unwrap() >= 1);
    assert!(r["receipt_hash"].is_string());
    assert!(r["node_sig"].is_string());
    assert!(r["receipt"]["node_id"].is_string());

    let receipt_node_id = r["receipt"]["node_id"].as_str().unwrap();
    assert_eq!(receipt_node_id, &node_id_hex, "Receipt node_id should match node identity");

    assert!(r["receipt"]["cost_attestation"]["total_llm_input_tokens"].as_u64().unwrap() > 0);
    assert!(r["receipt"]["cost_attestation"]["total_llm_output_tokens"].as_u64().unwrap() > 0);
    assert_eq!(r["receipt"]["cost_attestation"]["total_tool_calls"].as_u64().unwrap(), 0);
}

/// E2E: opend_memoryDigest returns version map from memory store.
#[tokio::test]
async fn e2e_memory_digest() {
    use opend_core::store::memory_store::MemoryEntry;

    let state = test_state();
    let server = RpcServer::new("127.0.0.1", 0, state);
    let router = server.test_router();

    // Without memory store, should return error
    let body = json!({"jsonrpc":"2.0","id":1,"method":"opend_memoryDigest","params":{}});
    let resp = router.clone().oneshot(
        Request::builder().method("POST").uri("/rpc")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&body).unwrap())).unwrap(),
    ).await.unwrap();
    let result = response_json(resp).await;
    assert!(result["error"].is_object(), "Should fail without memory store: {result}");

    // Now test with in-memory sqlite store
    let tmp_dir = std::env::temp_dir().join(format!("opend_test_{}", rand::random::<u32>()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db_path = tmp_dir.join("memory_test.db");
    let db_url = format!("sqlite:{}", db_path.display());

    let mem_store = Arc::new(
        opend_core::store::sqlite_memory_store::SqliteMemoryStore::new(&db_url).await.unwrap()
    );

    let entry = MemoryEntry {
        agent_id: "agent-a".into(),
        version: 5,
        encrypted_blob: vec![1, 2, 3],
        blob_hash: [42u8; 32],
        owner_pubkey: [0u8; 33],
        owner_signature: [0u8; 65],
        created_at: String::new(),
    };
    mem_store.put(entry).await.unwrap();

    let entry2 = MemoryEntry {
        agent_id: "agent-b".into(),
        version: 3,
        encrypted_blob: vec![4, 5, 6],
        blob_hash: [43u8; 32],
        owner_pubkey: [0u8; 33],
        owner_signature: [0u8; 65],
        created_at: String::new(),
    };
    mem_store.put(entry2).await.unwrap();

    let mut state2 = test_state();
    state2.memory_store = Some(mem_store as Arc<dyn opend_core::store::memory_store::MemoryStore>);
    let server2 = RpcServer::new("127.0.0.1", 0, state2);
    let router2 = server2.test_router();

    let resp = router2.oneshot(
        Request::builder().method("POST").uri("/rpc")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&body).unwrap())).unwrap(),
    ).await.unwrap();
    let result = response_json(resp).await;
    let versions = &result["result"]["versions"];
    assert_eq!(versions["agent-a"].as_u64().unwrap(), 5);
    assert_eq!(versions["agent-b"].as_u64().unwrap(), 3);

    std::fs::remove_dir_all(&tmp_dir).ok();
}

#[tokio::test]
async fn e2e_get_receipts_recent_status() {
    use opend_core::types::{
        CostAttestation, ExecutionReceipt, SignedReceipt,
    };

    let state = test_state();
    let receipt_store = state.receipt_store.clone();

    let receipt1 = SignedReceipt {
        receipt: ExecutionReceipt {
            version: 1,
            task_id: [1u8; 32],
            task_spec_hash: [2u8; 32],
            policy_hash: [3u8; 32],
            result_hash: [4u8; 32],
            trace_root: [5u8; 32],
            trace_count: 1,
            cost_attestation: CostAttestation {
                total_llm_input_tokens: 100,
                total_llm_output_tokens: 50,
                total_tool_calls: 1,
                total_compute_ms: 500,
                total_cost_microdollars: 1000,
                model_costs: vec![],
                provider_evidence_hash: [6u8; 32],
            },
            started_at: 1000,
            finished_at: 2000,
            node_id: [7u8; 20],
            receipt_seq: 0,
            prev_receipt_hash: [0u8; 32],
        },
        receipt_hash: [8u8; 32],
        node_sig: [9u8; 65],
    };

    let receipt2 = SignedReceipt {
        receipt: ExecutionReceipt {
            task_id: [11u8; 32],
            ..receipt1.receipt.clone()
        },
        receipt_hash: [12u8; 32],
        node_sig: [9u8; 65],
    };

    receipt_store.insert(&receipt1, &[]).await.unwrap();
    receipt_store.insert(&receipt2, &[]).await.unwrap();

    // Mark receipt1 as anchored
    receipt_store
        .mark_anchored(&[TaskId::new([1u8; 32])], 1)
        .await
        .unwrap();

    let server = RpcServer::new("127.0.0.1", 0, state);
    let router = server.test_router();

    // "unanchored" should return only 1
    let body_unanchored = json!({
        "jsonrpc": "2.0", "id": 1,
        "method": "opend_getReceipts",
        "params": { "status": "unanchored" }
    });
    let resp = router.clone().oneshot(
        Request::builder().method("POST").uri("/rpc")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&body_unanchored).unwrap())).unwrap(),
    ).await.unwrap();
    let result = response_json(resp).await;
    assert_eq!(result["result"]["count"].as_u64().unwrap(), 1);

    // "recent" should return both (anchored + unanchored)
    let body_recent = json!({
        "jsonrpc": "2.0", "id": 2,
        "method": "opend_getReceipts",
        "params": { "status": "recent" }
    });
    let resp = router.clone().oneshot(
        Request::builder().method("POST").uri("/rpc")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&body_recent).unwrap())).unwrap(),
    ).await.unwrap();
    let result = response_json(resp).await;
    assert_eq!(result["result"]["count"].as_u64().unwrap(), 2);
}
