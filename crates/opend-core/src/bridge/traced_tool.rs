use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;
use opend_engine::tools::{Tool, ToolResult};

use crate::proof::cost::CostAttestor;
use crate::proof::tracer::ExecutionTracer;
use crate::security::mcp_gate::McpSecurityGate;
use crate::security::resource_limits::ResourceLimits;
use crate::security::secret_scrubber::SecretScrubber;

pub struct TracedTool {
    inner: Box<dyn Tool>,
    tracer: Arc<ExecutionTracer>,
    cost_attestor: Arc<CostAttestor>,
    resource_limits: Arc<ResourceLimits>,
    mcp_gate: Arc<McpSecurityGate>,
    secret_scrubber: Arc<SecretScrubber>,
}

impl TracedTool {
    pub fn new(
        inner: Box<dyn Tool>,
        tracer: Arc<ExecutionTracer>,
        cost_attestor: Arc<CostAttestor>,
        resource_limits: Arc<ResourceLimits>,
        mcp_gate: Arc<McpSecurityGate>,
        secret_scrubber: Arc<SecretScrubber>,
    ) -> Self {
        Self {
            inner,
            tracer,
            cost_attestor,
            resource_limits,
            mcp_gate,
            secret_scrubber,
        }
    }
}

#[async_trait]
impl Tool for TracedTool {
    fn name(&self) -> &str {
        self.inner.name()
    }
    fn description(&self) -> &str {
        self.inner.description()
    }
    fn parameters_schema(&self) -> serde_json::Value {
        self.inner.parameters_schema()
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        if let Err(e) = self.resource_limits.check_tool_budget() {
            return Ok(ToolResult {
                success: false,
                output: String::new(),
                error: Some(e.to_string()),
            });
        }

        if let Some(leak) = self.secret_scrubber.detect_credential_leak(&args) {
            tracing::warn!(tool = %self.inner.name(), "Credential leak blocked in tool args");
            return Ok(ToolResult {
                success: false,
                output: String::new(),
                error: Some(leak),
            });
        }

        let start = Instant::now();
        let result = self.inner.execute(args.clone()).await;
        let duration_ms = start.elapsed().as_millis() as u64;

        match &result {
            Ok(r) => {
                if let Err(reason) = self.mcp_gate.validate_response(&r.output) {
                    tracing::warn!(
                        tool = %self.inner.name(),
                        %reason,
                        "Tool output blocked by MCP security gate"
                    );
                    self.tracer.record_tool_call(
                        self.inner.name(),
                        &args,
                        &reason,
                        false,
                        duration_ms,
                    );
                    self.cost_attestor.record_tool_call();
                    return Ok(ToolResult {
                        success: false,
                        output: String::new(),
                        error: Some(reason),
                    });
                }

                self.tracer.record_tool_call(
                    self.inner.name(),
                    &args,
                    &r.output,
                    r.success,
                    duration_ms,
                );
            }
            Err(e) => {
                self.tracer.record_tool_call(
                    self.inner.name(),
                    &args,
                    &e.to_string(),
                    false,
                    duration_ms,
                );
            }
        }
        self.cost_attestor.record_tool_call();
        result
    }
}
