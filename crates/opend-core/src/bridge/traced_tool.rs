use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;
use opend_engine::security::policy::ToolOperation;
use opend_engine::security::SecurityPolicy;
use opend_engine::tools::{Tool, ToolResult};

use crate::proof::cost::CostAttestor;
use crate::proof::tracer::ExecutionTracer;
use crate::security::resource_limits::ResourceLimits;

pub struct TracedTool {
    inner: Box<dyn Tool>,
    tracer: Arc<ExecutionTracer>,
    cost_attestor: Arc<CostAttestor>,
    resource_limits: Arc<ResourceLimits>,
    security_policy: Option<Arc<SecurityPolicy>>,
}

impl TracedTool {
    pub fn new(
        inner: Box<dyn Tool>,
        tracer: Arc<ExecutionTracer>,
        cost_attestor: Arc<CostAttestor>,
        resource_limits: Arc<ResourceLimits>,
    ) -> Self {
        Self {
            inner,
            tracer,
            cost_attestor,
            resource_limits,
            security_policy: None,
        }
    }

    pub fn with_security_policy(mut self, policy: Arc<SecurityPolicy>) -> Self {
        self.security_policy = Some(policy);
        self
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

        if let Some(policy) = &self.security_policy {
            if let Err(msg) = policy.enforce_tool_operation(ToolOperation::Act, self.inner.name()) {
                return Ok(ToolResult {
                    success: false,
                    output: String::new(),
                    error: Some(msg),
                });
            }
        }

        let start = Instant::now();
        let result = self.inner.execute(args.clone()).await;
        let duration_ms = start.elapsed().as_millis() as u64;

        match &result {
            Ok(r) => {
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
