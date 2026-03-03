use async_trait::async_trait;
use serde_json::Value;

use crate::providers::ChatMessage;
use crate::providers::ChatResponse;
use crate::tools::ToolResult;

/// Lifecycle hooks injected into the ReAct agent loop.
///
/// `opend-core` implements this trait to dispatch observability events
/// and security checks at each phase of execution.
#[async_trait]
pub trait ExecutionHooks: Send + Sync {
    async fn pre_llm_call(&self, _messages: &[ChatMessage]) -> anyhow::Result<()> {
        Ok(())
    }
    async fn post_llm_call(&self, _response: &ChatResponse) -> anyhow::Result<()> {
        Ok(())
    }
    async fn pre_tool_call(&self, _tool: &str, _args: &Value) -> anyhow::Result<()> {
        Ok(())
    }
    async fn post_tool_call(&self, _tool: &str, _result: &ToolResult) -> anyhow::Result<()> {
        Ok(())
    }
    async fn on_iteration_end(&self, _iteration: u32) -> anyhow::Result<()> {
        Ok(())
    }
}

pub struct NoopHooks;

#[async_trait]
impl ExecutionHooks for NoopHooks {}
