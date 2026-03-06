use crate::config::{MemoryConfig, PolicyConfig, ToolAuth, ToolConfig};
use serde::{Deserialize, Serialize};

/// Reference to a skill, provided by dApp in the RPC request.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum SkillRef {
    Inline { skill_md: String },
    Url { url: String, auth: Option<ToolAuth> },
    Registry { query: String, registry_url: Option<String> },
    Named { name: String },
}

/// 32-byte identifier for a task, derived from the request content hash.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TaskId(pub [u8; 32]);

impl TaskId {
    pub fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub fn to_hex(&self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }
}

impl std::fmt::Display for TaskId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "0x{}", self.to_hex())
    }
}

/// Incoming RPC request to execute an AI task.
///
/// The dApp sends this via `opend_execute`. The `provider` field carries
/// the LLM credentials which are zeroized after use. Inline agent
/// definition fields (`tools`, `policy`, `memory`, `temperature`,
/// `system_prompt`) allow dApps to send full task specs without
/// pre-configured agent profiles on the node.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecuteRequest {
    pub agent: String,
    pub intent: String,
    pub inputs: serde_json::Value,
    pub provider: ProviderSpec,
    pub idempotency_key: Option<String>,
    #[serde(default)]
    pub memory_key: Option<String>,
    #[serde(default)]
    pub memory_signature: Option<String>,
    #[serde(default)]
    pub memory_owner_pubkey: Option<String>,
    #[serde(default)]
    pub tools: Option<Vec<ToolConfig>>,
    #[serde(default)]
    pub policy: Option<PolicyConfig>,
    #[serde(default)]
    pub memory: Option<MemoryConfig>,
    #[serde(default)]
    pub temperature: Option<f64>,
    #[serde(default)]
    pub system_prompt: Option<String>,
    #[serde(default)]
    pub skills: Option<Vec<SkillRef>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderSpec {
    pub provider_type: String,
    pub model: String,
    pub api_key: String,
    pub base_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecuteResponse {
    pub task_id: TaskId,
    pub result: serde_json::Value,
    pub receipt: SignedReceipt,
    pub cost: CostAttestation,
}

/// Finite state machine for a task's lifecycle in the pipeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TaskState {
    Received,
    Validating,
    Queued,
    Connecting,
    Executing,
    Proving,
    Persisting,
    Completed,
    Failed { error: String, retryable: bool },
    Rejected { reason: String },
}

impl std::fmt::Display for TaskState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Received => write!(f, "received"),
            Self::Validating => write!(f, "validating"),
            Self::Queued => write!(f, "queued"),
            Self::Connecting => write!(f, "connecting"),
            Self::Executing => write!(f, "executing"),
            Self::Proving => write!(f, "proving"),
            Self::Persisting => write!(f, "persisting"),
            Self::Completed => write!(f, "completed"),
            Self::Failed { .. } => write!(f, "failed"),
            Self::Rejected { .. } => write!(f, "rejected"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskSpec {
    pub task_id: TaskId,
    pub agent: String,
    pub intent: String,
    pub inputs: serde_json::Value,
    #[serde(with = "hex_bytes32")]
    pub policy_hash: [u8; 32],
    #[serde(with = "hex_bytes32")]
    pub spec_hash: [u8; 32],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OpType {
    ToolCall,
    LlmCall,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OpStatus {
    Success,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraceEntry {
    pub seq: u32,
    pub op_type: OpType,
    pub name: String,
    #[serde(with = "hex_bytes32")]
    pub input_hash: [u8; 32],
    #[serde(with = "hex_bytes32")]
    pub output_hash: [u8; 32],
    pub timestamp_ms: u64,
    pub duration_ms: u64,
    pub status: OpStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelCost {
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_microdollars: u64,
}

/// Raw resource consumption attestation (not pricing).
///
/// The node records what was consumed; Layer 3 (Coordination) determines
/// the market price.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CostAttestation {
    pub total_llm_input_tokens: u64,
    pub total_llm_output_tokens: u64,
    pub total_tool_calls: u32,
    pub total_compute_ms: u64,
    pub total_cost_microdollars: u64,
    pub model_costs: Vec<ModelCost>,
    #[serde(with = "hex_bytes32")]
    pub provider_evidence_hash: [u8; 32],
}

/// EIP-712-style execution receipt containing the full attestation
/// of what the node did during task execution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionReceipt {
    pub version: u8,
    #[serde(with = "hex_bytes32")]
    pub task_id: [u8; 32],
    #[serde(with = "hex_bytes32")]
    pub task_spec_hash: [u8; 32],
    #[serde(with = "hex_bytes32")]
    pub policy_hash: [u8; 32],
    #[serde(with = "hex_bytes32")]
    pub result_hash: [u8; 32],
    #[serde(with = "hex_bytes32")]
    pub trace_root: [u8; 32],
    pub trace_count: u32,
    pub cost_attestation: CostAttestation,
    pub started_at: u64,
    pub finished_at: u64,
    #[serde(with = "hex_bytes20")]
    pub node_id: [u8; 20],
    pub receipt_seq: u64,
    #[serde(with = "hex_bytes32")]
    pub prev_receipt_hash: [u8; 32],
}

/// A receipt with the node's secp256k1 signature, ready for L1 anchoring.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedReceipt {
    pub receipt: ExecutionReceipt,
    #[serde(with = "hex_bytes32")]
    pub receipt_hash: [u8; 32],
    #[serde(with = "sig_bytes")]
    pub node_sig: [u8; 65],
}

mod hex_bytes32 {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8; 32], serializer: S) -> Result<S::Ok, S::Error> {
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        hex.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[u8; 32], D::Error> {
        let hex = String::deserialize(deserializer)?;
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0))
            .collect();
        let mut arr = [0u8; 32];
        let len = bytes.len().min(32);
        arr[..len].copy_from_slice(&bytes[..len]);
        Ok(arr)
    }
}

mod hex_bytes20 {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8; 20], serializer: S) -> Result<S::Ok, S::Error> {
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        hex.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[u8; 20], D::Error> {
        let hex = String::deserialize(deserializer)?;
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0))
            .collect();
        let mut arr = [0u8; 20];
        let len = bytes.len().min(20);
        arr[..len].copy_from_slice(&bytes[..len]);
        Ok(arr)
    }
}

mod sig_bytes {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8; 65], serializer: S) -> Result<S::Ok, S::Error> {
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        hex.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[u8; 65], D::Error> {
        let hex = String::deserialize(deserializer)?;
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0))
            .collect();
        let mut arr = [0u8; 65];
        let len = bytes.len().min(65);
        arr[..len].copy_from_slice(&bytes[..len]);
        Ok(arr)
    }
}
