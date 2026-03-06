use std::sync::Arc;

use async_trait::async_trait;
use opend_engine::observability::Observer;

use crate::bridge::{create_provider_from_spec, RetryProvider, TracedProvider, TracedTool};
use crate::config::ToolConfig;
use crate::observability::ObservingHooks;
use crate::pool::ToolPool;
use crate::proof::cost::CostAttestor;
use crate::proof::tracer::ExecutionTracer;
use crate::security::credential_guard::CredentialGuard;
use crate::security::domain_filter::DomainFilter;
use crate::security::mcp_gate::McpSecurityGate;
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

fn tool_endpoint(config: &ToolConfig) -> Option<&str> {
    match config {
        ToolConfig::Mcp { endpoint, .. } | ToolConfig::Http { endpoint, .. } => Some(endpoint),
        ToolConfig::Wasm { .. } | ToolConfig::BuiltIn { .. } => None,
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

        let domain_filter = DomainFilter::from_policy(&agent.policy);
        let mcp_gate = McpSecurityGate::new(
            ctx.config
                .as_ref()
                .map(|c| c.security.mcp_gate.clone())
                .unwrap_or_default(),
        );

        let filtered_tools: Vec<ToolConfig> = agent
            .tools
            .iter()
            .filter(|tc| {
                if let Some(ep) = tool_endpoint(tc) {
                    if let Err(reason) = domain_filter.check(ep) {
                        tracing::warn!(endpoint = %ep, %reason, "Tool blocked by domain filter");
                        return false;
                    }
                }
                true
            })
            .cloned()
            .collect();

        let inner_provider = create_provider_from_spec(&credential)?;
        let inner_provider = Box::new(RetryProvider::new(inner_provider));

        let tracer = Arc::new(ExecutionTracer::new());
        let cost_attestor = Arc::new(CostAttestor::new());
        let limits = Arc::new(ResourceLimits::from_policy(&agent.policy));

        let traced = TracedProvider::new(
            inner_provider,
            tracer.clone(),
            cost_attestor.clone(),
            limits.clone(),
            ctx.request.provider.model.clone(),
        );

        let tools = self
            .tool_pool
            .resolve_tools(&ctx.request.agent, &filtered_tools)
            .await;
        if tools.is_empty() {
            tracing::debug!("No tools resolved for agent {}", ctx.request.agent);
        }

        let mcp_gate = Arc::new(mcp_gate);
        let secret_scrubber = ctx.secret_scrubber.clone();
        let traced_tools: Vec<Box<dyn opend_engine::tools::Tool>> = tools
            .into_iter()
            .map(|tool| -> Box<dyn opend_engine::tools::Tool> {
                Box::new(TracedTool::new(
                    tool,
                    tracer.clone(),
                    cost_attestor.clone(),
                    limits.clone(),
                    mcp_gate.clone(),
                    secret_scrubber.clone(),
                ))
            })
            .collect();
        ctx.tools = Some(traced_tools);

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
