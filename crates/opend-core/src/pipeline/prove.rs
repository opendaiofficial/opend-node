use async_trait::async_trait;

use crate::identity::NodeIdentity;
use crate::proof::merkle::merkle_root;
use crate::proof::receipt::ReceiptBuilder;
use crate::types::TaskState;

use super::context::PipelineContext;
use super::stage::Stage;

pub struct ProveStage {
    identity: std::sync::Arc<NodeIdentity>,
}

impl ProveStage {
    pub fn new(identity: std::sync::Arc<NodeIdentity>) -> Self {
        Self { identity }
    }
}

#[async_trait]
impl Stage for ProveStage {
    fn id(&self) -> &str {
        "prove"
    }

    async fn execute(&self, ctx: &mut PipelineContext) -> anyhow::Result<()> {
        ctx.set_state(TaskState::Proving);

        let tracer = ctx
            .tracer
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No tracer in context"))?;
        let cost_attestor = ctx
            .cost_attestor
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No cost attestor in context"))?;
        let spec = ctx
            .spec
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No task spec in context"))?;

        let trace_hashes = tracer.trace_hashes();
        let trace_root = merkle_root(&trace_hashes).unwrap_or([0u8; 32]);
        let trace_count = trace_hashes.len() as u32;
        let cost_attestation = cost_attestor.finalize();

        let result = ctx
            .result
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No result in context"))?;

        let now = chrono::Utc::now().timestamp_millis() as u64;
        let started_at = now.saturating_sub(ctx.started_at.elapsed().as_millis() as u64);

        let signed = ReceiptBuilder::new(&ctx.task_id, self.identity.node_id())
            .task_spec_hash(spec.spec_hash)
            .policy_hash(spec.policy_hash)
            .result(result)
            .trace(trace_root, trace_count)
            .cost(cost_attestation)
            .timestamps(started_at, now)
            .sign(&self.identity)?;

        ctx.receipt = Some(signed);
        Ok(())
    }
}
