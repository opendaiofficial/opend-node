#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use async_trait::async_trait;
    use opend_engine::providers::{ChatMessage, ChatRequest, ChatResponse, Provider, TokenUsage};
    use opend_engine::tools::{Tool, ToolResult};

    use crate::bridge::{TracedProvider, TracedTool};
    use crate::config::PolicyConfig;
    use crate::security::mcp_gate::McpSecurityGate;
    use crate::security::secret_scrubber::SecretScrubber;
    use crate::proof::cost::CostAttestor;
    use crate::proof::tracer::ExecutionTracer;
    use crate::security::resource_limits::ResourceLimits;

    struct MockTool {
        name: String,
    }

    #[async_trait]
    impl Tool for MockTool {
        fn name(&self) -> &str {
            &self.name
        }
        fn description(&self) -> &str {
            "A mock tool for testing"
        }
        fn parameters_schema(&self) -> serde_json::Value {
            serde_json::json!({})
        }

        async fn execute(&self, _args: serde_json::Value) -> anyhow::Result<ToolResult> {
            Ok(ToolResult {
                success: true,
                output: "mock output".into(),
                error: None,
            })
        }
    }

    struct FailingTool;

    #[async_trait]
    impl Tool for FailingTool {
        fn name(&self) -> &str {
            "failing_tool"
        }
        fn description(&self) -> &str {
            "Always fails"
        }
        fn parameters_schema(&self) -> serde_json::Value {
            serde_json::json!({})
        }

        async fn execute(&self, _args: serde_json::Value) -> anyhow::Result<ToolResult> {
            anyhow::bail!("Tool execution failed")
        }
    }

    struct MockProvider;

    #[async_trait]
    impl Provider for MockProvider {
        async fn chat_with_system(
            &self,
            _system_prompt: Option<&str>,
            _message: &str,
            _model: &str,
            _temperature: f64,
        ) -> anyhow::Result<String> {
            Ok("mock response".into())
        }

        async fn chat(
            &self,
            _request: ChatRequest<'_>,
            _model: &str,
            _temperature: f64,
        ) -> anyhow::Result<ChatResponse> {
            Ok(ChatResponse {
                text: Some("mock response".into()),
                tool_calls: vec![],
                usage: Some(TokenUsage {
                    input_tokens: Some(100),
                    output_tokens: Some(50),
                }),
                reasoning_content: None,
                stop_reason: None,
                raw_stop_reason: None,
            })
        }
    }

    fn make_limits(max_tool: u32, max_llm: u32) -> Arc<ResourceLimits> {
        Arc::new(ResourceLimits::from_policy(&PolicyConfig {
            max_tool_calls: max_tool,
            max_llm_calls: max_llm,
            timeout_secs: 60,
            ..PolicyConfig::default()
        }))
    }

    #[tokio::test]
    async fn traced_tool_records_successful_call() {
        let tracer = Arc::new(ExecutionTracer::new());
        let cost = Arc::new(CostAttestor::new());
        let limits = make_limits(10, 10);

        let traced = TracedTool::new(
            Box::new(MockTool {
                name: "test_tool".into(),
            }),
            tracer.clone(),
            cost.clone(),
            limits,
            Arc::new(McpSecurityGate::new(Default::default())),
            Arc::new(SecretScrubber::new()),
        );

        let result = traced.execute(serde_json::json!({"arg": 1})).await.unwrap();
        assert!(result.success);
        assert_eq!(result.output, "mock output");

        let entries = tracer.finalize();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "test_tool");

        let att = cost.finalize();
        assert_eq!(att.total_tool_calls, 1);
    }

    #[tokio::test]
    async fn traced_tool_records_failed_call() {
        let tracer = Arc::new(ExecutionTracer::new());
        let cost = Arc::new(CostAttestor::new());
        let limits = make_limits(10, 10);

        let traced = TracedTool::new(Box::new(FailingTool), tracer.clone(), cost.clone(), limits, Arc::new(McpSecurityGate::new(Default::default())), Arc::new(SecretScrubber::new()));

        let result = traced.execute(serde_json::json!({})).await;
        assert!(result.is_err());

        let entries = tracer.finalize();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "failing_tool");

        let att = cost.finalize();
        assert_eq!(att.total_tool_calls, 1);
    }

    #[tokio::test]
    async fn traced_tool_enforces_budget() {
        let tracer = Arc::new(ExecutionTracer::new());
        let cost = Arc::new(CostAttestor::new());
        let limits = make_limits(1, 10);

        let traced = TracedTool::new(
            Box::new(MockTool {
                name: "limited".into(),
            }),
            tracer.clone(),
            cost.clone(),
            limits,
            Arc::new(McpSecurityGate::new(Default::default())),
            Arc::new(SecretScrubber::new()),
        );

        let r1 = traced.execute(serde_json::json!({})).await.unwrap();
        assert!(r1.success);

        let r2 = traced.execute(serde_json::json!({})).await.unwrap();
        assert!(!r2.success);
        assert!(r2.error.unwrap().contains("max_tool_calls"));
    }

    #[tokio::test]
    async fn traced_tool_delegates_spec() {
        let tracer = Arc::new(ExecutionTracer::new());
        let cost = Arc::new(CostAttestor::new());
        let limits = make_limits(10, 10);

        let traced = TracedTool::new(
            Box::new(MockTool {
                name: "spec_test".into(),
            }),
            tracer,
            cost,
            limits,
            Arc::new(McpSecurityGate::new(Default::default())),
            Arc::new(SecretScrubber::new()),
        );

        assert_eq!(traced.name(), "spec_test");
        assert_eq!(traced.description(), "A mock tool for testing");
    }

    #[tokio::test]
    async fn traced_provider_records_chat() {
        let tracer = Arc::new(ExecutionTracer::new());
        let cost = Arc::new(CostAttestor::new());
        let limits = make_limits(10, 10);

        let traced = TracedProvider::new(
            Box::new(MockProvider),
            tracer.clone(),
            cost.clone(),
            limits,
            "gpt-4o".into(),
        );

        let messages = vec![ChatMessage::user("hello")];
        let request = ChatRequest {
            messages: &messages,
            tools: None,
        };
        let response = traced.chat(request, "gpt-4o", 0.7).await.unwrap();
        assert_eq!(response.text_or_empty(), "mock response");

        let entries = tracer.finalize();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "gpt-4o");

        let att = cost.finalize();
        assert_eq!(att.total_llm_input_tokens, 100);
        assert_eq!(att.total_llm_output_tokens, 50);
    }

    #[tokio::test]
    async fn traced_provider_enforces_llm_budget() {
        let tracer = Arc::new(ExecutionTracer::new());
        let cost = Arc::new(CostAttestor::new());
        let limits = make_limits(10, 1);

        let traced = TracedProvider::new(
            Box::new(MockProvider),
            tracer,
            cost,
            limits,
            "gpt-4o".into(),
        );

        let messages = vec![ChatMessage::user("hello")];
        let request = ChatRequest {
            messages: &messages,
            tools: None,
        };

        let r1 = traced.chat(request, "gpt-4o", 0.7).await;
        assert!(r1.is_ok());

        let r2 = traced.chat(request, "gpt-4o", 0.7).await;
        assert!(r2.is_err());
        assert!(r2.unwrap_err().to_string().contains("max_llm_calls"));
    }

    #[tokio::test]
    async fn traced_provider_delegates_capabilities() {
        let tracer = Arc::new(ExecutionTracer::new());
        let cost = Arc::new(CostAttestor::new());
        let limits = make_limits(10, 10);

        let traced = TracedProvider::new(
            Box::new(MockProvider),
            tracer,
            cost,
            limits,
            "gpt-4o".into(),
        );

        assert!(!traced.supports_native_tools());
        assert!(!traced.supports_vision());
        assert!(!traced.supports_streaming());
    }
}
