use std::sync::Arc;
use std::time::Instant;

use opend_engine::hooks::ExecutionHooks;
use opend_engine::providers::Provider;
use opend_engine::tools::Tool;

use crate::config::{AgentProfile, NodeConfig};
use crate::proof::cost::CostAttestor;
use crate::proof::tracer::ExecutionTracer;
use crate::security::credential_guard::CredentialGuard;
use crate::security::secret_scrubber::SecretScrubber;
use crate::security::task_isolation::TaskContext;
use crate::skill::LoadedSkill;
use crate::types::{ExecuteRequest, SignedReceipt, TaskId, TaskSpec, TaskState};

/// Carries all state through the pipeline stages.
///
/// Each stage reads from / writes to the context; this is the single mutable
/// object that flows through Validate → Connect → Execute → Prove → Persist.
pub struct PipelineContext {
    pub request: ExecuteRequest,
    pub task_id: TaskId,
    pub state: TaskState,
    pub agent: Option<AgentProfile>,
    pub spec: Option<TaskSpec>,
    pub credential: Option<CredentialGuard>,
    pub tools: Option<Vec<Box<dyn Tool>>>,
    pub provider: Option<Box<dyn Provider>>,
    pub tracer: Option<Arc<ExecutionTracer>>,
    pub cost_attestor: Option<Arc<CostAttestor>>,
    pub hooks: Option<Arc<dyn ExecutionHooks>>,
    pub task_context: Option<TaskContext>,
    pub result: Option<serde_json::Value>,
    pub receipt: Option<SignedReceipt>,
    pub started_at: Instant,
    pub secret_scrubber: Arc<SecretScrubber>,
    pub processed_memory: Option<serde_json::Value>,
    pub config: Option<Arc<NodeConfig>>,
    pub activated_skills: Vec<LoadedSkill>,
    pub node_skill_metadata: Vec<crate::skill::SkillMetadata>,
}

impl PipelineContext {
    pub fn new(request: ExecuteRequest, task_id: TaskId) -> Self {
        Self {
            request,
            task_id,
            state: TaskState::Received,
            agent: None,
            spec: None,
            credential: None,
            tools: None,
            provider: None,
            tracer: None,
            cost_attestor: None,
            hooks: None,
            task_context: None,
            result: None,
            receipt: None,
            started_at: Instant::now(),
            secret_scrubber: Arc::new(SecretScrubber::new()),
            processed_memory: None,
            config: None,
            activated_skills: Vec::new(),
            node_skill_metadata: Vec::new(),
        }
    }

    pub fn set_state(&mut self, state: TaskState) {
        self.state = state;
    }
}
