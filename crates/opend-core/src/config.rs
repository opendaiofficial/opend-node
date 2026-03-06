use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeConfig {
    pub node: NodeSection,
    pub rpc: RpcSection,
    #[serde(default)]
    pub agents: HashMap<String, AgentProfile>,
    #[serde(default)]
    pub scheduler: SchedulerSection,
    #[serde(default)]
    pub security: SecuritySection,
    #[serde(default)]
    pub storage: StorageSection,
    #[serde(default)]
    pub skills: SkillsConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeSection {
    pub key_file: PathBuf,
    #[serde(default = "default_max_workers")]
    pub max_workers: usize,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub router_url: Option<String>,
    /// Externally-reachable URL for this node (used when registering with the
    /// router). If omitted, the node builds a URL from `rpc.host` and
    /// `rpc.port`, which may be unreachable when `host` is `0.0.0.0`.
    #[serde(default)]
    pub public_url: Option<String>,
    #[serde(default)]
    pub allowed_providers: Vec<String>,
    #[serde(default)]
    pub max_policy: PolicyConfig,
}

fn default_max_workers() -> usize {
    4
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcSection {
    #[serde(default = "default_host")]
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    pub tls: Option<TlsConfig>,
    #[serde(default)]
    pub rate_limit: RateLimitConfig,
}

fn default_host() -> String {
    "0.0.0.0".into()
}
fn default_port() -> u16 {
    4269
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TlsConfig {
    pub cert_file: PathBuf,
    pub key_file: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RateLimitConfig {
    #[serde(default = "default_rps")]
    pub requests_per_second: u32,
    #[serde(default = "default_burst")]
    pub burst: u32,
}

fn default_rps() -> u32 {
    10
}
fn default_burst() -> u32 {
    20
}

impl Default for RateLimitConfig {
    fn default() -> Self {
        Self {
            requests_per_second: default_rps(),
            burst: default_burst(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AgentProfile {
    #[serde(default)]
    pub tools: Vec<ToolConfig>,
    #[serde(default)]
    pub allowed_providers: Vec<String>,
    #[serde(default)]
    pub policy: PolicyConfig,
    #[serde(default)]
    pub memory: MemoryConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryConfig {
    #[serde(default)]
    pub strategy: StrategyKind,
    #[serde(default = "default_max_entries")]
    pub max_entries: usize,
    #[serde(default = "default_keep_first")]
    pub keep_first: usize,
    #[serde(default = "default_keep_last")]
    pub keep_last: usize,
}

fn default_max_entries() -> usize {
    50
}
fn default_keep_first() -> usize {
    2
}
fn default_keep_last() -> usize {
    5
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            strategy: StrategyKind::default(),
            max_entries: default_max_entries(),
            keep_first: default_keep_first(),
            keep_last: default_keep_last(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum StrategyKind {
    #[default]
    Passthrough,
    Truncate,
    RollingSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ToolAuth {
    Bearer { token: String },
    Header { name: String, value: String },
    Basic { username: String, password: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ToolConfig {
    Mcp {
        endpoint: String,
        #[serde(default)]
        auth: Option<ToolAuth>,
    },
    Http {
        endpoint: String,
        name: String,
    },
    Wasm {
        path: PathBuf,
        #[serde(default)]
        allowed_hosts: Vec<String>,
        #[serde(default)]
        allowed_paths: std::collections::HashMap<String, String>,
        #[serde(default = "default_wasm_memory_mb")]
        max_memory_mb: u32,
    },
    #[serde(rename = "builtin")]
    BuiltIn {
        name: String,
    },
}

fn default_wasm_memory_mb() -> u32 {
    64
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PolicyConfig {
    #[serde(default = "default_max_tool_calls")]
    pub max_tool_calls: u32,
    #[serde(default = "default_max_llm_calls")]
    pub max_llm_calls: u32,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    #[serde(default)]
    pub allowed_domains: Vec<String>,
    #[serde(default)]
    pub blocked_domains: Vec<String>,
}

fn default_max_tool_calls() -> u32 {
    20
}
fn default_max_llm_calls() -> u32 {
    10
}
fn default_timeout_secs() -> u64 {
    120
}

impl Default for PolicyConfig {
    fn default() -> Self {
        Self {
            max_tool_calls: default_max_tool_calls(),
            max_llm_calls: default_max_llm_calls(),
            timeout_secs: default_timeout_secs(),
            allowed_domains: Vec::new(),
            blocked_domains: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchedulerSection {
    #[serde(default = "default_max_queue")]
    pub max_queue_depth: usize,
    #[serde(default)]
    pub circuit_breaker: CircuitBreakerConfig,
}

fn default_max_queue() -> usize {
    100
}

impl Default for SchedulerSection {
    fn default() -> Self {
        Self {
            max_queue_depth: default_max_queue(),
            circuit_breaker: CircuitBreakerConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CircuitBreakerConfig {
    #[serde(default = "default_failure_threshold")]
    pub failure_threshold: u32,
    #[serde(default = "default_recovery_timeout")]
    pub recovery_timeout_secs: u64,
}

fn default_failure_threshold() -> u32 {
    5
}
fn default_recovery_timeout() -> u64 {
    30
}

impl Default for CircuitBreakerConfig {
    fn default() -> Self {
        Self {
            failure_threshold: default_failure_threshold(),
            recovery_timeout_secs: default_recovery_timeout(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SecuritySection {
    #[serde(default)]
    pub mcp_gate: McpGateConfig,
    #[serde(default)]
    pub coordination_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpGateConfig {
    #[serde(default = "default_max_response_size")]
    pub max_response_size_bytes: usize,
    #[serde(default = "default_max_response_time")]
    pub max_response_time_secs: u64,
    #[serde(default)]
    pub detect_injection: bool,
}

fn default_max_response_size() -> usize {
    1_048_576
}
fn default_max_response_time() -> u64 {
    30
}

impl Default for McpGateConfig {
    fn default() -> Self {
        Self {
            max_response_size_bytes: default_max_response_size(),
            max_response_time_secs: default_max_response_time(),
            detect_injection: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageSection {
    #[serde(default = "default_receipts_db")]
    pub receipts_db: PathBuf,
    #[serde(default = "default_memory_db")]
    pub memory_db: PathBuf,
}

fn default_receipts_db() -> PathBuf {
    PathBuf::from("./data/receipts.db")
}

fn default_memory_db() -> PathBuf {
    PathBuf::from("./data/memory.db")
}

impl Default for StorageSection {
    fn default() -> Self {
        Self {
            receipts_db: default_receipts_db(),
            memory_db: default_memory_db(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillsConfig {
    #[serde(default = "default_skills_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub dirs: Vec<PathBuf>,
    #[serde(default)]
    pub registry_url: Option<String>,
    #[serde(default = "default_skill_cache_ttl")]
    pub cache_ttl_secs: u64,
    #[serde(default = "default_max_inline_skill_bytes")]
    pub max_inline_skill_bytes: usize,
    /// When true, any skill resolution failure aborts the request with an error.
    /// When false (default), failures are logged as warnings and included in
    /// the response `warnings` array.
    #[serde(default)]
    pub strict_skills: bool,
    #[serde(default)]
    pub entries: HashMap<String, SkillEntryConfig>,
}

fn default_skills_enabled() -> bool {
    true
}

fn default_skill_cache_ttl() -> u64 {
    3600
}

fn default_max_inline_skill_bytes() -> usize {
    32_768
}

impl Default for SkillsConfig {
    fn default() -> Self {
        Self {
            enabled: default_skills_enabled(),
            dirs: vec![PathBuf::from("./skills")],
            registry_url: None,
            cache_ttl_secs: default_skill_cache_ttl(),
            max_inline_skill_bytes: default_max_inline_skill_bytes(),
            strict_skills: false,
            entries: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SkillEntryConfig {
    #[serde(default)]
    pub enabled: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserConfig {
    #[serde(default)]
    pub enabled: bool,
    pub service_url: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default = "default_browser_session_timeout")]
    pub session_timeout_secs: u64,
    #[serde(default = "default_browser_max_sessions")]
    pub max_concurrent_sessions: u32,
}

fn default_browser_session_timeout() -> u64 {
    120
}

fn default_browser_max_sessions() -> u32 {
    2
}

impl Default for BrowserConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            service_url: None,
            api_key: None,
            session_timeout_secs: default_browser_session_timeout(),
            max_concurrent_sessions: default_browser_max_sessions(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserialize_minimal_config() {
        let json = r#"{
            "node": { "key_file": "/tmp/key" },
            "rpc": {}
        }"#;
        let config: NodeConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.node.key_file.to_str().unwrap(), "/tmp/key");
        assert_eq!(config.node.max_workers, 4);
        assert_eq!(config.rpc.host, "0.0.0.0");
        assert_eq!(config.rpc.port, 4269);
        assert!(config.agents.is_empty());
    }

    #[test]
    fn deserialize_full_config() {
        let json = r#"{
            "node": { "key_file": "/data/node.key", "max_workers": 8 },
            "rpc": { "host": "127.0.0.1", "port": 8080 },
            "agents": {
                "test-agent": {
                    "tools": [{"type": "mcp", "endpoint": "http://localhost:3000"}],
                    "allowed_providers": ["openai"],
                    "policy": { "max_tool_calls": 50, "max_llm_calls": 25, "timeout_secs": 300 }
                }
            },
            "scheduler": { "max_queue_depth": 200 }
        }"#;
        let config: NodeConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.node.max_workers, 8);
        assert_eq!(config.rpc.port, 8080);
        assert_eq!(config.agents.len(), 1);
        let agent = config.agents.get("test-agent").unwrap();
        assert_eq!(agent.policy.max_tool_calls, 50);
        assert_eq!(agent.policy.max_llm_calls, 25);
        assert_eq!(config.scheduler.max_queue_depth, 200);
    }

    #[test]
    fn serialize_roundtrip() {
        let config = NodeConfig {
            node: NodeSection {
                key_file: "/tmp/key".into(),
                max_workers: 4,
                name: None,
                router_url: None,
                public_url: None,
                allowed_providers: Vec::new(),
                max_policy: PolicyConfig::default(),
            },
            rpc: RpcSection {
                host: "0.0.0.0".into(),
                port: 4269,
                tls: None,
                rate_limit: RateLimitConfig::default(),
            },
            agents: HashMap::new(),
            scheduler: SchedulerSection::default(),
            security: SecuritySection::default(),
            storage: StorageSection::default(),
            skills: SkillsConfig::default(),
        };
        let json = serde_json::to_string(&config).unwrap();
        let deserialized: NodeConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(deserialized.node.max_workers, config.node.max_workers);
        assert_eq!(deserialized.rpc.port, config.rpc.port);
    }

    #[test]
    fn default_values() {
        assert_eq!(PolicyConfig::default().max_tool_calls, 20);
        assert_eq!(PolicyConfig::default().max_llm_calls, 10);
        assert_eq!(PolicyConfig::default().timeout_secs, 120);
        assert_eq!(RateLimitConfig::default().requests_per_second, 10);
        assert_eq!(RateLimitConfig::default().burst, 20);
        assert_eq!(CircuitBreakerConfig::default().failure_threshold, 5);
        assert_eq!(CircuitBreakerConfig::default().recovery_timeout_secs, 30);
        assert_eq!(SchedulerSection::default().max_queue_depth, 100);
        assert_eq!(
            StorageSection::default().receipts_db.to_str().unwrap(),
            "./data/receipts.db"
        );
    }

    #[test]
    fn tool_config_variants() {
        let mcp: ToolConfig =
            serde_json::from_str(r#"{"type": "mcp", "endpoint": "http://localhost:3000"}"#)
                .unwrap();
        assert!(matches!(mcp, ToolConfig::Mcp { endpoint, .. } if endpoint == "http://localhost:3000"));

        let http: ToolConfig = serde_json::from_str(
            r#"{"type": "http", "endpoint": "http://api.example.com", "name": "search"}"#,
        )
        .unwrap();
        assert!(
            matches!(http, ToolConfig::Http { endpoint, name } if endpoint == "http://api.example.com" && name == "search")
        );
    }

    #[test]
    fn mcp_gate_config_defaults() {
        let config = McpGateConfig::default();
        assert_eq!(config.max_response_size_bytes, 1_048_576);
        assert_eq!(config.max_response_time_secs, 30);
        assert!(config.detect_injection);
    }
}
