use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::agent::{run_execution, ExecutionConfig};
use crate::hooks::ExecutionHooks;
use crate::providers::{ChatMessage, ChatRequest, ChatResponse, Provider, TokenUsage, ToolCall};
use crate::tools::{Tool, ToolResult};

struct MockProvider {
    responses: parking_lot::Mutex<Vec<ChatResponse>>,
}

impl MockProvider {
    fn with_responses(responses: Vec<ChatResponse>) -> Self {
        let mut r = responses;
        r.reverse();
        Self {
            responses: parking_lot::Mutex::new(r),
        }
    }

    fn text_response(text: &str) -> ChatResponse {
        ChatResponse {
            text: Some(text.to_string()),
            tool_calls: vec![],
            usage: Some(TokenUsage {
                input_tokens: Some(10),
                output_tokens: Some(20),
            }),
            reasoning_content: None,
            stop_reason: None,
            raw_stop_reason: None,
        }
    }

    fn tool_response(tool_name: &str, args: &str) -> ChatResponse {
        ChatResponse {
            text: None,
            tool_calls: vec![ToolCall {
                id: "call_1".into(),
                name: tool_name.into(),
                arguments: args.into(),
            }],
            usage: Some(TokenUsage {
                input_tokens: Some(15),
                output_tokens: Some(5),
            }),
            reasoning_content: None,
            stop_reason: None,
            raw_stop_reason: None,
        }
    }
}

#[async_trait]
impl Provider for MockProvider {
    async fn chat_with_system(
        &self,
        _system: Option<&str>,
        _message: &str,
        _model: &str,
        _temp: f64,
    ) -> anyhow::Result<String> {
        Ok("mock".into())
    }

    async fn chat(
        &self,
        _request: ChatRequest<'_>,
        _model: &str,
        _temperature: f64,
    ) -> anyhow::Result<ChatResponse> {
        let mut responses = self.responses.lock();
        match responses.pop() {
            Some(r) => Ok(r),
            None => Ok(MockProvider::text_response("fallback response")),
        }
    }
}

struct EchoTool;

#[async_trait]
impl Tool for EchoTool {
    fn name(&self) -> &str {
        "echo"
    }
    fn description(&self) -> &str {
        "Echoes input back"
    }
    fn parameters_schema(&self) -> serde_json::Value {
        json!({"type": "object", "properties": {"text": {"type": "string"}}})
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let text = args.get("text").and_then(|v| v.as_str()).unwrap_or("empty");
        Ok(ToolResult {
            success: true,
            output: format!("echo: {text}"),
            error: None,
        })
    }
}

struct FailTool;

#[async_trait]
impl Tool for FailTool {
    fn name(&self) -> &str {
        "fail"
    }
    fn description(&self) -> &str {
        "Always fails"
    }
    fn parameters_schema(&self) -> serde_json::Value {
        json!({})
    }

    async fn execute(&self, _args: serde_json::Value) -> anyhow::Result<ToolResult> {
        Ok(ToolResult {
            success: false,
            output: String::new(),
            error: Some("tool failure".into()),
        })
    }
}

struct CountingHooks {
    pre_llm: AtomicU32,
    post_llm: AtomicU32,
    pre_tool: AtomicU32,
    post_tool: AtomicU32,
    iterations: AtomicU32,
}

impl CountingHooks {
    fn new() -> Self {
        Self {
            pre_llm: AtomicU32::new(0),
            post_llm: AtomicU32::new(0),
            pre_tool: AtomicU32::new(0),
            post_tool: AtomicU32::new(0),
            iterations: AtomicU32::new(0),
        }
    }
}

#[async_trait]
impl ExecutionHooks for CountingHooks {
    async fn pre_llm_call(&self, _messages: &[ChatMessage]) -> anyhow::Result<()> {
        self.pre_llm.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    async fn post_llm_call(&self, _response: &ChatResponse) -> anyhow::Result<()> {
        self.post_llm.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    async fn pre_tool_call(&self, _tool: &str, _args: &serde_json::Value) -> anyhow::Result<()> {
        self.pre_tool.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    async fn post_tool_call(&self, _tool: &str, _result: &ToolResult) -> anyhow::Result<()> {
        self.post_tool.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    async fn on_iteration_end(&self, _iteration: u32) -> anyhow::Result<()> {
        self.iterations.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

#[tokio::test]
async fn simple_text_response() {
    let provider =
        MockProvider::with_responses(vec![MockProvider::text_response("Hello from the AI")]);
    let tools: Vec<Box<dyn Tool>> = vec![];

    let output = run_execution(
        &provider,
        &tools,
        "say hello",
        &json!({}),
        ExecutionConfig::default(),
    )
    .await
    .unwrap();

    assert_eq!(output.result_text, "Hello from the AI");
    assert_eq!(output.total_llm_calls, 1);
    assert_eq!(output.total_tool_calls, 0);
    assert_eq!(output.iterations, 1);
}

#[tokio::test]
async fn tool_call_then_final_response() {
    let provider = MockProvider::with_responses(vec![
        MockProvider::tool_response("echo", r#"{"text": "world"}"#),
        MockProvider::text_response("Done: echo returned world"),
    ]);
    let tools: Vec<Box<dyn Tool>> = vec![Box::new(EchoTool)];

    let output = run_execution(
        &provider,
        &tools,
        "echo something",
        &json!({}),
        ExecutionConfig::default(),
    )
    .await
    .unwrap();

    assert_eq!(output.result_text, "Done: echo returned world");
    assert_eq!(output.total_llm_calls, 2);
    assert_eq!(output.total_tool_calls, 1);
}

#[tokio::test]
async fn missing_tool_returns_error_in_history() {
    let provider = MockProvider::with_responses(vec![
        MockProvider::tool_response("nonexistent", "{}"),
        MockProvider::text_response("Handled missing tool"),
    ]);
    let tools: Vec<Box<dyn Tool>> = vec![];

    let output = run_execution(
        &provider,
        &tools,
        "use tool",
        &json!({}),
        ExecutionConfig::default(),
    )
    .await
    .unwrap();

    assert_eq!(output.result_text, "Handled missing tool");
    assert_eq!(output.total_tool_calls, 1);
}

#[tokio::test]
async fn max_iterations_reached() {
    let provider = MockProvider::with_responses(vec![
        MockProvider::tool_response("echo", r#"{"text": "a"}"#),
        MockProvider::tool_response("echo", r#"{"text": "b"}"#),
        MockProvider::tool_response("echo", r#"{"text": "c"}"#),
    ]);
    let tools: Vec<Box<dyn Tool>> = vec![Box::new(EchoTool)];

    let config = ExecutionConfig {
        max_iterations: 2,
        ..Default::default()
    };
    let output = run_execution(&provider, &tools, "loop", &json!({}), config)
        .await
        .unwrap();

    assert_eq!(output.iterations, 2);
    assert!(output.total_tool_calls >= 2);
}

#[tokio::test]
async fn hooks_are_invoked() {
    let hooks = Arc::new(CountingHooks::new());
    let provider = MockProvider::with_responses(vec![
        MockProvider::tool_response("echo", r#"{"text": "hi"}"#),
        MockProvider::text_response("done"),
    ]);
    let tools: Vec<Box<dyn Tool>> = vec![Box::new(EchoTool)];

    let config = ExecutionConfig {
        hooks: Some(hooks.clone()),
        ..Default::default()
    };
    run_execution(&provider, &tools, "hook test", &json!({}), config)
        .await
        .unwrap();

    assert_eq!(hooks.pre_llm.load(Ordering::Relaxed), 2);
    assert_eq!(hooks.post_llm.load(Ordering::Relaxed), 2);
    assert_eq!(hooks.pre_tool.load(Ordering::Relaxed), 1);
    assert_eq!(hooks.post_tool.load(Ordering::Relaxed), 1);
    assert_eq!(hooks.iterations.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn cancellation_stops_execution() {
    let token = CancellationToken::new();
    token.cancel();

    let provider =
        MockProvider::with_responses(vec![MockProvider::text_response("should not reach")]);
    let tools: Vec<Box<dyn Tool>> = vec![];

    let config = ExecutionConfig {
        cancellation_token: Some(token),
        ..Default::default()
    };
    let result = run_execution(&provider, &tools, "cancel", &json!({}), config).await;
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("cancelled"));
}

#[tokio::test]
async fn token_usage_is_accumulated() {
    let provider = MockProvider::with_responses(vec![
        MockProvider::tool_response("echo", r#"{"text": "x"}"#),
        MockProvider::text_response("final"),
    ]);
    let tools: Vec<Box<dyn Tool>> = vec![Box::new(EchoTool)];

    let output = run_execution(
        &provider,
        &tools,
        "count tokens",
        &json!({}),
        ExecutionConfig::default(),
    )
    .await
    .unwrap();

    assert_eq!(output.total_input_tokens, 25); // 15 + 10
    assert_eq!(output.total_output_tokens, 25); // 5 + 20
}

#[tokio::test]
async fn failed_tool_result_added_to_history() {
    let provider = MockProvider::with_responses(vec![
        MockProvider::tool_response("fail", "{}"),
        MockProvider::text_response("recovered from failure"),
    ]);
    let tools: Vec<Box<dyn Tool>> = vec![Box::new(FailTool)];

    let output = run_execution(
        &provider,
        &tools,
        "use fail tool",
        &json!({}),
        ExecutionConfig::default(),
    )
    .await
    .unwrap();

    assert_eq!(output.result_text, "recovered from failure");
    assert_eq!(output.total_tool_calls, 1);
}

#[tokio::test]
async fn execution_config_default() {
    let config = ExecutionConfig::default();
    assert_eq!(config.max_iterations, 20);
    assert_eq!(config.temperature, 0.7);
    assert!(config.hooks.is_none());
    assert!(config.cancellation_token.is_none());
}

#[tokio::test]
async fn tool_spec_generation() {
    let tool = EchoTool;
    let spec = tool.spec();
    assert_eq!(spec.name, "echo");
    assert_eq!(spec.description, "Echoes input back");
    assert!(spec.parameters.is_object());
}
