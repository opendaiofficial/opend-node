#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use async_trait::async_trait;

    use crate::pipeline::context::PipelineContext;
    use crate::pipeline::stage::{PipelineRunner, Stage};
    use crate::types::{ExecuteRequest, ProviderSpec, TaskId, TaskState};

    fn make_context() -> PipelineContext {
        PipelineContext::new(
            ExecuteRequest {
                agent: "test".into(),
                intent: "hello".into(),
                inputs: serde_json::json!({}),
                provider: ProviderSpec {
                    provider_type: "openai".into(),
                    model: "gpt-4o".into(),
                    api_key: "key".into(),
                    base_url: None,
                },
                idempotency_key: None,
                memory_key: None,
                memory_signature: None,
                memory_owner_pubkey: None,
                tools: None,
                policy: None,
                memory: None,
                temperature: None,
                system_prompt: None,
                skills: None,
            },
            TaskId::new([0u8; 32]),
        )
    }

    struct SuccessStage(&'static str);

    #[async_trait]
    impl Stage for SuccessStage {
        fn id(&self) -> &str {
            self.0
        }
        async fn execute(&self, _ctx: &mut PipelineContext) -> anyhow::Result<()> {
            Ok(())
        }
    }

    struct FailStage(&'static str);

    #[async_trait]
    impl Stage for FailStage {
        fn id(&self) -> &str {
            self.0
        }
        async fn execute(&self, _ctx: &mut PipelineContext) -> anyhow::Result<()> {
            anyhow::bail!("Stage {} failed", self.0)
        }
    }

    struct TrackingStage {
        id: &'static str,
        executed: Arc<AtomicBool>,
        rolled_back: Arc<AtomicBool>,
    }

    impl TrackingStage {
        fn new(id: &'static str) -> (Self, Arc<AtomicBool>, Arc<AtomicBool>) {
            let executed = Arc::new(AtomicBool::new(false));
            let rolled_back = Arc::new(AtomicBool::new(false));
            (
                Self {
                    id,
                    executed: executed.clone(),
                    rolled_back: rolled_back.clone(),
                },
                executed,
                rolled_back,
            )
        }
    }

    #[async_trait]
    impl Stage for TrackingStage {
        fn id(&self) -> &str {
            self.id
        }
        async fn execute(&self, _ctx: &mut PipelineContext) -> anyhow::Result<()> {
            self.executed.store(true, Ordering::SeqCst);
            Ok(())
        }
        async fn rollback(&self, _ctx: &mut PipelineContext) -> anyhow::Result<()> {
            self.rolled_back.store(true, Ordering::SeqCst);
            Ok(())
        }
    }

    #[tokio::test]
    async fn pipeline_runs_all_stages() {
        let runner = PipelineRunner::new(vec![
            Box::new(SuccessStage("s1")),
            Box::new(SuccessStage("s2")),
            Box::new(SuccessStage("s3")),
        ]);
        let mut ctx = make_context();
        assert!(runner.run(&mut ctx).await.is_ok());
    }

    #[tokio::test]
    async fn pipeline_stops_on_failure() {
        let (s3, s3_exec, _) = TrackingStage::new("s3");
        let runner = PipelineRunner::new(vec![
            Box::new(SuccessStage("s1")),
            Box::new(FailStage("s2")),
            Box::new(s3),
        ]);
        let mut ctx = make_context();
        assert!(runner.run(&mut ctx).await.is_err());
        assert!(
            !s3_exec.load(Ordering::SeqCst),
            "s3 should not have executed"
        );
    }

    #[tokio::test]
    async fn pipeline_rolls_back_completed_on_failure() {
        let (s1, s1_exec, s1_rb) = TrackingStage::new("s1");
        let runner = PipelineRunner::new(vec![Box::new(s1), Box::new(FailStage("s2"))]);
        let mut ctx = make_context();
        assert!(runner.run(&mut ctx).await.is_err());
        assert!(s1_exec.load(Ordering::SeqCst), "s1 should have executed");
        assert!(
            s1_rb.load(Ordering::SeqCst),
            "s1 should have been rolled back"
        );
    }

    #[tokio::test]
    async fn empty_pipeline_succeeds() {
        let runner = PipelineRunner::new(vec![]);
        let mut ctx = make_context();
        assert!(runner.run(&mut ctx).await.is_ok());
    }

    #[test]
    fn context_initial_state() {
        let ctx = make_context();
        assert!(matches!(ctx.state, TaskState::Received));
        assert!(ctx.agent.is_none());
        assert!(ctx.receipt.is_none());
    }

    #[test]
    fn context_set_state() {
        let mut ctx = make_context();
        ctx.set_state(TaskState::Executing);
        assert!(matches!(ctx.state, TaskState::Executing));
    }
}
