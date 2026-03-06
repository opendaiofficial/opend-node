#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use serde_json::json;
    use tower::ServiceExt;

    use opend_core::config::*;
    use opend_core::identity::NodeIdentity;
    use opend_core::pool::ToolPool;
    use opend_core::scheduler::TaskScheduler;
    use opend_core::store::receipt_store::MemoryReceiptStore;
    use opend_engine::observability::NoopObserver;

    use crate::server::RpcServer;
    use crate::state::AppState;

    fn test_state() -> AppState {
        let key = k256::ecdsa::SigningKey::random(&mut rand::thread_rng());
        let identity = NodeIdentity::from_signing_key(key);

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

    fn build_rpc_request(method: &str, params: serde_json::Value) -> Request<Body> {
        let body = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params,
        });
        Request::builder()
            .method("POST")
            .uri("/rpc")
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&body).unwrap()))
            .unwrap()
    }

    async fn response_json(response: axum::http::Response<Body>) -> serde_json::Value {
        let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    #[tokio::test]
    async fn health_endpoint() {
        let state = test_state();
        let server = RpcServer::new("127.0.0.1", 0, state);
        let router = server.test_router();

        let req = Request::builder()
            .uri("/health")
            .body(Body::empty())
            .unwrap();

        let resp = router.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let json = response_json(resp).await;
        assert_eq!(json["status"], "ok");
    }

    #[tokio::test]
    async fn info_endpoint() {
        let state = test_state();
        let server = RpcServer::new("127.0.0.1", 0, state.clone());
        let router = server.test_router();

        let req = Request::builder().uri("/info").body(Body::empty()).unwrap();

        let resp = router.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let json = response_json(resp).await;
        assert_eq!(json["node_id"], state.identity.node_id_hex());
    }

    #[tokio::test]
    async fn rpc_unknown_method() {
        let state = test_state();
        let server = RpcServer::new("127.0.0.1", 0, state);
        let router = server.test_router();

        let req = build_rpc_request("nonexistent_method", json!({}));
        let resp = router.oneshot(req).await.unwrap();
        let json = response_json(resp).await;
        assert!(json["error"]["message"]
            .as_str()
            .unwrap()
            .contains("not found"));
    }

    #[tokio::test]
    async fn rpc_node_info() {
        let state = test_state();
        let server = RpcServer::new("127.0.0.1", 0, state.clone());
        let router = server.test_router();

        let req = build_rpc_request("opend_nodeInfo", json!({}));
        let resp = router.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let json = response_json(resp).await;
        assert_eq!(json["result"]["node_id"], state.identity.node_id_hex());
    }

    #[tokio::test]
    async fn rpc_status_not_found() {
        let state = test_state();
        let server = RpcServer::new("127.0.0.1", 0, state);
        let router = server.test_router();

        let req = build_rpc_request(
            "opend_status",
            json!({
                "task_id": "0000000000000000000000000000000000000000000000000000000000000001"
            }),
        );
        let resp = router.oneshot(req).await.unwrap();
        let json = response_json(resp).await;
        assert_eq!(json["result"]["status"], "not_found");
    }

    #[tokio::test]
    async fn rpc_receipt_not_found() {
        let state = test_state();
        let server = RpcServer::new("127.0.0.1", 0, state);
        let router = server.test_router();

        let req = build_rpc_request(
            "opend_receipt",
            json!({
                "task_id": "0000000000000000000000000000000000000000000000000000000000000001"
            }),
        );
        let resp = router.oneshot(req).await.unwrap();
        let json = response_json(resp).await;
        assert!(json["error"]["message"]
            .as_str()
            .unwrap()
            .contains("not found"));
    }

    #[tokio::test]
    async fn rpc_execute_invalid_params() {
        let state = test_state();
        let server = RpcServer::new("127.0.0.1", 0, state);
        let router = server.test_router();

        let req = build_rpc_request("opend_execute", json!({ "bad": "params" }));
        let resp = router.oneshot(req).await.unwrap();
        let json = response_json(resp).await;
        assert!(json["error"].is_object());
    }

    #[tokio::test]
    async fn rpc_execute_agent_not_found() {
        let state = test_state();
        let server = RpcServer::new("127.0.0.1", 0, state);
        let router = server.test_router();

        let req = build_rpc_request(
            "opend_execute",
            json!({
                "agent": "nonexistent-agent",
                "intent": "do something",
                "inputs": {},
                "provider": {
                    "provider_type": "openai",
                    "model": "gpt-4o",
                    "api_key": "sk-test"
                }
            }),
        );
        let resp = router.oneshot(req).await.unwrap();
        let json = response_json(resp).await;
        assert!(json["error"].is_object());
        assert!(json["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Execution failed"));
    }

    #[tokio::test]
    async fn metrics_endpoint() {
        let state = test_state();
        let server = RpcServer::new("127.0.0.1", 0, state);
        let router = server.test_router();

        let req = Request::builder()
            .uri("/metrics")
            .body(Body::empty())
            .unwrap();

        let resp = router.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn rpc_list_skills() {
        let state = test_state();
        let server = RpcServer::new("127.0.0.1", 0, state);
        let router = server.test_router();

        let req = build_rpc_request("opend_listSkills", json!({}));
        let resp = router.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let json = response_json(resp).await;
        assert!(json["result"]["skills"].is_array());
    }
}
