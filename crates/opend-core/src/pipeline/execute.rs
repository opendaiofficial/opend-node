use async_trait::async_trait;

use opend_engine::agent::{run_execution, ExecutionConfig};
use opend_engine::hooks::NoopHooks;

use crate::types::TaskState;

use super::context::PipelineContext;
use super::stage::Stage;

pub struct ExecuteStage;

#[async_trait]
impl Stage for ExecuteStage {
    fn id(&self) -> &str {
        "execute"
    }

    async fn execute(&self, ctx: &mut PipelineContext) -> anyhow::Result<()> {
        ctx.set_state(TaskState::Executing);

        let provider = ctx
            .provider
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No provider set in context"))?;

        let tools = ctx.tools.take().unwrap_or_default();

        let agent_config = ctx
            .agent
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No agent profile in context"))?;

        let hooks = ctx
            .hooks
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(NoopHooks));

        let exec_config = ExecutionConfig {
            provider_name: ctx.request.provider.provider_type.clone(),
            model: ctx.request.provider.model.clone(),
            temperature: 0.7,
            max_iterations: agent_config.policy.max_llm_calls as usize,
            cancellation_token: None,
            hooks: Some(hooks),
        };

        let output = run_execution(
            provider.as_ref(),
            &tools,
            &ctx.request.intent,
            &ctx.request.inputs,
            exec_config,
        )
        .await?;

        ctx.result = Some(serde_json::json!({
            "text": output.result_text,
            "iterations": output.iterations,
            "total_llm_calls": output.total_llm_calls,
            "total_tool_calls": output.total_tool_calls,
        }));

        Ok(())
    }
}
