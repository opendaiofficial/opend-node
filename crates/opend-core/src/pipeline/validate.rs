use async_trait::async_trait;
use sha3::{Digest, Keccak256};
use std::cmp::min;

use crate::config::{AgentProfile, NodeSection, PolicyConfig};
use crate::error::NodeError;
use crate::proof::canonical::canonical_hash;
use crate::types::{TaskId, TaskSpec, TaskState};

use super::context::PipelineContext;
use super::stage::Stage;

pub struct ValidateStage {
    agents: std::collections::HashMap<String, AgentProfile>,
    node_config: NodeSection,
}

impl ValidateStage {
    pub fn new(
        agents: std::collections::HashMap<String, AgentProfile>,
        node_config: NodeSection,
    ) -> Self {
        Self {
            agents,
            node_config,
        }
    }

    fn resolve_agent(&self, ctx: &PipelineContext) -> AgentProfile {
        let req = &ctx.request;
        if req.tools.is_some() || req.policy.is_some() || req.memory.is_some() {
            AgentProfile {
                tools: req.tools.clone().unwrap_or_default(),
                allowed_providers: Vec::new(),
                policy: req.policy.clone().unwrap_or_default(),
                memory: req.memory.clone().unwrap_or_default(),
            }
        } else if let Some(configured) = self.agents.get(&req.agent) {
            configured.clone()
        } else {
            AgentProfile::default()
        }
    }

    fn apply_policy_ceiling(request_policy: &PolicyConfig, ceiling: &PolicyConfig) -> PolicyConfig {
        PolicyConfig {
            max_tool_calls: min(request_policy.max_tool_calls, ceiling.max_tool_calls),
            max_llm_calls: min(request_policy.max_llm_calls, ceiling.max_llm_calls),
            timeout_secs: min(request_policy.timeout_secs, ceiling.timeout_secs),
            allowed_domains: request_policy.allowed_domains.clone(),
            blocked_domains: request_policy.blocked_domains.clone(),
        }
    }
}


#[async_trait]
impl Stage for ValidateStage {
    fn id(&self) -> &str {
        "validate"
    }

    async fn execute(&self, ctx: &mut PipelineContext) -> anyhow::Result<()> {
        ctx.set_state(TaskState::Validating);

        if !self.node_config.allowed_providers.is_empty()
            && !self
                .node_config
                .allowed_providers
                .contains(&ctx.request.provider.provider_type)
        {
            return Err(NodeError::ProviderNotAllowed {
                provider: ctx.request.provider.provider_type.clone(),
                agent: ctx.request.agent.clone(),
            }
            .into());
        }

        let mut agent = self.resolve_agent(ctx);
        agent.policy =
            Self::apply_policy_ceiling(&agent.policy, &self.node_config.max_policy);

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

        ctx.secret_scrubber.register_key(&ctx.request.provider.api_key);

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ToolConfig;
    use crate::types::{ExecuteRequest, ProviderSpec};
    use std::collections::HashMap;

    fn test_node_config(allowed: Vec<String>, max_policy: PolicyConfig) -> NodeSection {
        NodeSection {
            key_file: "/tmp/key".into(),
            max_workers: 4,
            name: None,
            router_url: None,
            public_url: None,
            allowed_providers: allowed,
            max_policy,
        }
    }

    fn test_request() -> ExecuteRequest {
        ExecuteRequest {
            agent: "test-agent".into(),
            intent: "test".into(),
            inputs: serde_json::json!({}),
            provider: ProviderSpec {
                provider_type: "openai".into(),
                model: "gpt-4o".into(),
                api_key: "sk-test".into(),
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
        }
    }

    #[tokio::test]
    async fn inline_agent_definition_used() {
        let stage = ValidateStage::new(HashMap::new(), test_node_config(vec![], PolicyConfig::default()));
        let mut req = test_request();
        req.tools = Some(vec![ToolConfig::Http {
            endpoint: "http://example.com".into(),
            name: "my_tool".into(),
        }]);
        req.policy = Some(PolicyConfig {
            max_llm_calls: 5,
            ..PolicyConfig::default()
        });
        let mut ctx = PipelineContext::new(req, TaskId::new([0; 32]));
        stage.execute(&mut ctx).await.unwrap();
        let agent = ctx.agent.unwrap();
        assert_eq!(agent.tools.len(), 1);
        assert_eq!(agent.policy.max_llm_calls, 5);
    }

    #[tokio::test]
    async fn configured_agent_fallback() {
        let mut agents = HashMap::new();
        agents.insert(
            "test-agent".into(),
            AgentProfile {
                policy: PolicyConfig {
                    max_llm_calls: 7,
                    ..PolicyConfig::default()
                },
                ..AgentProfile::default()
            },
        );
        let stage = ValidateStage::new(agents, test_node_config(vec![], PolicyConfig::default()));
        let mut ctx = PipelineContext::new(test_request(), TaskId::new([0; 32]));
        stage.execute(&mut ctx).await.unwrap();
        assert_eq!(ctx.agent.unwrap().policy.max_llm_calls, 7);
    }

    #[tokio::test]
    async fn default_agent_when_no_match() {
        let stage = ValidateStage::new(HashMap::new(), test_node_config(vec![], PolicyConfig::default()));
        let mut ctx = PipelineContext::new(test_request(), TaskId::new([0; 32]));
        stage.execute(&mut ctx).await.unwrap();
        assert_eq!(ctx.agent.unwrap().policy.max_llm_calls, PolicyConfig::default().max_llm_calls);
    }

    #[tokio::test]
    async fn policy_ceiling_enforced() {
        let stage = ValidateStage::new(
            HashMap::new(),
            test_node_config(vec![], PolicyConfig {
                max_llm_calls: 3,
                max_tool_calls: 5,
                timeout_secs: 60,
                ..PolicyConfig::default()
            }),
        );
        let mut req = test_request();
        req.policy = Some(PolicyConfig {
            max_llm_calls: 100,
            max_tool_calls: 200,
            timeout_secs: 600,
            ..PolicyConfig::default()
        });
        let mut ctx = PipelineContext::new(req, TaskId::new([0; 32]));
        stage.execute(&mut ctx).await.unwrap();
        let p = &ctx.agent.unwrap().policy;
        assert_eq!(p.max_llm_calls, 3);
        assert_eq!(p.max_tool_calls, 5);
        assert_eq!(p.timeout_secs, 60);
    }

    #[tokio::test]
    async fn provider_not_allowed_rejected() {
        let stage = ValidateStage::new(
            HashMap::new(),
            test_node_config(vec!["anthropic".into()], PolicyConfig::default()),
        );
        let mut ctx = PipelineContext::new(test_request(), TaskId::new([0; 32]));
        let err = stage.execute(&mut ctx).await.unwrap_err();
        assert!(err.to_string().contains("Provider not allowed"));
    }

    #[tokio::test]
    async fn provider_allowed_passes() {
        let stage = ValidateStage::new(
            HashMap::new(),
            test_node_config(vec!["openai".into()], PolicyConfig::default()),
        );
        let mut ctx = PipelineContext::new(test_request(), TaskId::new([0; 32]));
        assert!(stage.execute(&mut ctx).await.is_ok());
    }

    #[tokio::test]
    async fn empty_allowed_providers_accepts_all() {
        let stage = ValidateStage::new(
            HashMap::new(),
            test_node_config(vec![], PolicyConfig::default()),
        );
        let mut ctx = PipelineContext::new(test_request(), TaskId::new([0; 32]));
        assert!(stage.execute(&mut ctx).await.is_ok());
    }

    #[test]
    fn policy_ceiling_min_applied() {
        let req = PolicyConfig { max_llm_calls: 100, max_tool_calls: 200, timeout_secs: 600, ..Default::default() };
        let ceiling = PolicyConfig { max_llm_calls: 10, max_tool_calls: 50, timeout_secs: 300, ..Default::default() };
        let result = ValidateStage::apply_policy_ceiling(&req, &ceiling);
        assert_eq!(result.max_llm_calls, 10);
        assert_eq!(result.max_tool_calls, 50);
        assert_eq!(result.timeout_secs, 300);
    }
}
