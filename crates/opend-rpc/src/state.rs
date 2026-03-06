use std::collections::HashMap;
use std::sync::Arc;

use opend_core::config::NodeConfig;
use opend_core::gossip::GossipService;
use opend_core::identity::NodeIdentity;
use opend_core::pool::ToolPool;
use opend_core::scheduler::TaskScheduler;
use opend_core::skill::SkillIndex;
use opend_core::store::memory_store::MemoryStore;
use opend_core::store::receipt_store::ReceiptStore;
use opend_engine::observability::Observer;
use metrics_exporter_prometheus::PrometheusHandle;
use parking_lot::RwLock;
use tokio::sync::broadcast;

use opend_core::config::AgentProfile;

/// Real-time execution event for the SSE stream.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ExecutionEvent {
    pub task_id: String,
    pub event_type: String,
    pub data: serde_json::Value,
    pub timestamp: String,
}

/// Shared application state passed to Axum handlers via `State<AppState>`.
#[derive(Clone)]
pub struct AppState {
    pub identity: Arc<NodeIdentity>,
    pub agents: Arc<HashMap<String, AgentProfile>>,
    pub receipt_store: Arc<dyn ReceiptStore>,
    pub memory_store: Option<Arc<dyn MemoryStore>>,
    pub scheduler: Arc<TaskScheduler>,
    pub tool_pool: Arc<ToolPool>,
    pub observer: Arc<dyn Observer>,
    pub config: Arc<NodeConfig>,
    pub prometheus_handle: Option<PrometheusHandle>,
    pub event_bus: Arc<broadcast::Sender<ExecutionEvent>>,
    pub gossip: Option<Arc<GossipService>>,
    pub skill_index: Arc<RwLock<SkillIndex>>,
}
