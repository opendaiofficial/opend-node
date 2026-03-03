use async_trait::async_trait;

use super::context::PipelineContext;

/// A single pipeline stage (Validate, Connect, Execute, Prove, Persist).
///
/// Implement `execute` for the forward path and optionally `rollback`
/// for compensating actions when a later stage fails.
#[async_trait]
pub trait Stage: Send + Sync {
    fn id(&self) -> &str;
    async fn execute(&self, ctx: &mut PipelineContext) -> anyhow::Result<()>;
    async fn rollback(&self, _ctx: &mut PipelineContext) -> anyhow::Result<()> {
        Ok(())
    }
}

/// Runs an ordered list of [`Stage`]s, rolling back on failure.
///
/// Modelled after reth's stage pipeline: stages execute sequentially and
/// any failure triggers reverse-order rollback of all previously completed
/// stages.
pub struct PipelineRunner {
    stages: Vec<Box<dyn Stage>>,
}

impl PipelineRunner {
    pub fn new(stages: Vec<Box<dyn Stage>>) -> Self {
        Self { stages }
    }

    pub async fn run(&self, ctx: &mut PipelineContext) -> anyhow::Result<()> {
        let mut completed: Vec<&str> = Vec::new();
        for stage in &self.stages {
            tracing::info!(stage = stage.id(), "Pipeline stage starting");
            match stage.execute(ctx).await {
                Ok(()) => {
                    tracing::info!(stage = stage.id(), "Pipeline stage completed");
                    completed.push(stage.id());
                }
                Err(e) => {
                    tracing::error!(stage = stage.id(), error = %e, "Pipeline stage failed, rolling back");
                    for &id in completed.iter().rev() {
                        if let Some(s) = self.stages.iter().find(|s| s.id() == id) {
                            if let Err(rb_err) = s.rollback(ctx).await {
                                tracing::warn!(stage = id, error = %rb_err, "Rollback failed");
                            }
                        }
                    }
                    return Err(e);
                }
            }
        }
        Ok(())
    }
}
