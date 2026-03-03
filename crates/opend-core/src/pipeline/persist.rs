use std::sync::Arc;

use async_trait::async_trait;

use crate::store::receipt_store::ReceiptStore;
use crate::types::TaskState;

use super::context::PipelineContext;
use super::stage::Stage;

pub struct PersistStage {
    store: Arc<dyn ReceiptStore>,
}

impl PersistStage {
    pub fn new(store: Arc<dyn ReceiptStore>) -> Self {
        Self { store }
    }
}

#[async_trait]
impl Stage for PersistStage {
    fn id(&self) -> &str {
        "persist"
    }

    async fn execute(&self, ctx: &mut PipelineContext) -> anyhow::Result<()> {
        ctx.set_state(TaskState::Persisting);

        let receipt = ctx
            .receipt
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No receipt in context"))?;
        let tracer = ctx
            .tracer
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No tracer in context"))?;

        let traces = tracer.finalize();
        self.store.insert(receipt, &traces).await?;

        ctx.set_state(TaskState::Completed);
        Ok(())
    }

    async fn rollback(&self, ctx: &mut PipelineContext) -> anyhow::Result<()> {
        self.store.delete(&ctx.task_id).await?;
        Ok(())
    }
}
