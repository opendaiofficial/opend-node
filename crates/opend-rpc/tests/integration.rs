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
    };

    AppState {
        identity: Arc::new(identity),
        agents: Arc::new(agents),
        receipt_store: Arc::new(MemoryReceiptStore::new()),
        scheduler: Arc::new(TaskScheduler::new(
            100,
            5,
            4,
            CircuitBreakerConfig::default(),
        )),
        tool_pool: Arc::new(ToolPool::new()),
        observer: Arc::new(NoopObserver),
        config: Arc::new(config),
        prometheus_handle: None,
        event_bus: Arc::new(tokio::sync::broadcast::channel(64).0),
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
    };

    let task_id = TaskId::new([0u8; 32]);
    let mut ctx = PipelineContext::new(request, task_id);

    // Run validate and connect
    let validate = ValidateStage::new(agents);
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
    assert_eq!(json["result"]["agent"], "test-agent");
    assert!(json["result"]["policy"]["max_llm_calls"].is_number());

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
        receipt_json["result"]["receipt_hash"].is_array(),
        "Receipt missing hash: {receipt_json}"
    );
    assert!(
        receipt_json["result"]["node_sig"].is_string(),
        "Receipt missing signature: {receipt_json}"
    );
}
