use async_trait::async_trait;
use sha3::{Digest, Keccak256};

use crate::config::AgentProfile;
use crate::error::NodeError;
use crate::proof::canonical::canonical_hash;
use crate::types::{TaskId, TaskSpec, TaskState};

use super::context::PipelineContext;
use super::stage::Stage;

pub struct ValidateStage {
    agents: std::collections::HashMap<String, AgentProfile>,
}

impl ValidateStage {
    pub fn new(agents: std::collections::HashMap<String, AgentProfile>) -> Self {
        Self { agents }
    }
}

#[async_trait]
impl Stage for ValidateStage {
    fn id(&self) -> &str {
        "validate"
    }

    async fn execute(&self, ctx: &mut PipelineContext) -> anyhow::Result<()> {
        ctx.set_state(TaskState::Validating);

        let agent = self
            .agents
            .get(&ctx.request.agent)
            .cloned()
            .ok_or_else(|| NodeError::AgentNotFound(ctx.request.agent.clone()))?;

        if !agent.allowed_providers.is_empty()
            && !agent
                .allowed_providers
                .contains(&ctx.request.provider.provider_type)
        {
            return Err(NodeError::ProviderNotAllowed {
                provider: ctx.request.provider.provider_type.clone(),
                agent: ctx.request.agent.clone(),
            }
            .into());
        }

        let task_id_input = format!(
            "{}:{}:{}:{}",
            ctx.request.agent,
            ctx.request.intent,
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0),
            uuid::Uuid::new_v4()
        );
        let task_id_bytes: [u8; 32] = Keccak256::digest(task_id_input.as_bytes()).into();
        ctx.task_id = TaskId::new(task_id_bytes);

        let spec_hash = canonical_hash(&serde_json::json!({
            "agent": ctx.request.agent,
            "intent": ctx.request.intent,
            "inputs": ctx.request.inputs,
        }))?;

        let policy_hash = canonical_hash(&agent.policy)?;

        ctx.spec = Some(TaskSpec {
            task_id: ctx.task_id.clone(),
            agent: ctx.request.agent.clone(),
            intent: ctx.request.intent.clone(),
            inputs: ctx.request.inputs.clone(),
            policy_hash,
            spec_hash,
        });
        ctx.agent = Some(agent);

        Ok(())
    }
}
