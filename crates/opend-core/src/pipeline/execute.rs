use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use opend_engine::agent::{run_execution, ExecutionConfig};
use opend_engine::hooks::NoopHooks;

use crate::memory;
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

        let (clean_inputs, processed_memory) =
            memory::process_memory(&ctx.request.inputs, &agent_config.memory);
        ctx.processed_memory = processed_memory.clone();

        let hooks = ctx
            .hooks
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(NoopHooks));

        let cancellation_token = CancellationToken::new();
        if let Some(ref task_ctx) = ctx.task_context {
            let remaining = task_ctx.remaining();
            let token = cancellation_token.clone();
            tokio::spawn(async move {
                tokio::time::sleep(remaining).await;
                token.cancel();
            });
        }

        let temperature = ctx.request.temperature.unwrap_or(0.7);
        let system_prompt = ctx.request.system_prompt.clone();

        let exec_config = ExecutionConfig {
            provider_name: ctx.request.provider.provider_type.clone(),
            model: ctx.request.provider.model.clone(),
            temperature,
            max_iterations: agent_config.policy.max_llm_calls as usize,
            cancellation_token: Some(cancellation_token),
            hooks: Some(hooks),
            system_prompt,
        };

        let output = run_execution(
            provider.as_ref(),
            &tools,
            &ctx.request.intent,
            &clean_inputs,
            exec_config,
        )
        .await?;

        let scrubbed_text = ctx.secret_scrubber.scrub(&output.result_text);

        let result_json = serde_json::json!({
            "text": scrubbed_text,
            "iterations": output.iterations,
            "total_llm_calls": output.total_llm_calls,
            "total_tool_calls": output.total_tool_calls,
        });

        ctx.result = Some(memory::attach_memory(&result_json, ctx.processed_memory.take()));

        Ok(())
    }
}
