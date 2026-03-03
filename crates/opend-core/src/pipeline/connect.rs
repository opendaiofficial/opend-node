use std::sync::Arc;

use async_trait::async_trait;
use opend_engine::observability::Observer;

use crate::bridge::{create_provider_from_spec, TracedProvider};
use crate::observability::ObservingHooks;
use crate::pool::ToolPool;
use crate::proof::cost::CostAttestor;
use crate::proof::tracer::ExecutionTracer;
use crate::security::credential_guard::CredentialGuard;
use crate::security::resource_limits::ResourceLimits;
use crate::security::task_isolation::TaskContext;
use crate::types::TaskState;

use super::context::PipelineContext;
use super::stage::Stage;

pub struct ConnectStage {
    tool_pool: Arc<ToolPool>,
    observer: Arc<dyn Observer>,
}

impl ConnectStage {
    pub fn new(tool_pool: Arc<ToolPool>, observer: Arc<dyn Observer>) -> Self {
        Self {
            tool_pool,
            observer,
        }
    }
}

#[async_trait]
impl Stage for ConnectStage {
    fn id(&self) -> &str {
        "connect"
    }

    async fn execute(&self, ctx: &mut PipelineContext) -> anyhow::Result<()> {
        ctx.set_state(TaskState::Connecting);

        let credential = CredentialGuard::from_request(&ctx.request.provider);

        let agent = ctx
            .agent
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No agent profile in context"))?;

        let inner_provider = create_provider_from_spec(&credential)?;

        let tracer = Arc::new(ExecutionTracer::new());
        let cost_attestor = Arc::new(CostAttestor::new());
        let limits = Arc::new(ResourceLimits::from_policy(&agent.policy));

        let traced = TracedProvider::new(
            inner_provider,
            tracer.clone(),
            cost_attestor.clone(),
            limits,
            ctx.request.provider.model.clone(),
        );

        let tools = self
            .tool_pool
            .resolve_tools(&ctx.request.agent, &agent.tools)
            .await;
        if tools.is_empty() {
            tracing::warn!("No tools resolved for agent {}", ctx.request.agent);
        }
        ctx.tools = Some(tools);

        let task_ctx = TaskContext::new(
            ctx.task_id.clone(),
            std::time::Duration::from_secs(agent.policy.timeout_secs),
            std::path::Path::new("./data/scratch"),
        );
        if let Err(e) = task_ctx.ensure_scratch_dir() {
            tracing::warn!(error = %e, "Failed to create scratch dir, continuing without");
        }
        ctx.task_context = Some(task_ctx);

        let hooks = ObservingHooks::new(
            self.observer.clone(),
            ctx.request.provider.provider_type.clone(),
            ctx.request.provider.model.clone(),
        );
        ctx.hooks = Some(Arc::new(hooks));

        ctx.credential = Some(credential);
        ctx.tracer = Some(tracer);
        ctx.cost_attestor = Some(cost_attestor);
        ctx.provider = Some(Box::new(traced));

        Ok(())
    }

    async fn rollback(&self, ctx: &mut PipelineContext) -> anyhow::Result<()> {
        ctx.credential = None;
        ctx.tools = None;
        ctx.provider = None;
        ctx.tracer = None;
        ctx.cost_attestor = None;
        ctx.hooks = None;
        ctx.task_context = None;
        Ok(())
    }
}
