use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use tokio::sync::Semaphore;

use crate::config::CircuitBreakerConfig;
use crate::types::{ExecuteRequest, TaskId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    Low = 0,
    Normal = 1,
    High = 2,
}

impl PartialOrd for Priority {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Priority {
    fn cmp(&self, other: &Self) -> Ordering {
        (*self as u8).cmp(&(*other as u8))
    }
}

pub struct QueuedTask {
    pub task_id: TaskId,
    pub request: ExecuteRequest,
    pub priority: Priority,
    pub enqueued_at: Instant,
}

impl PartialEq for QueuedTask {
    fn eq(&self, other: &Self) -> bool {
        self.task_id == other.task_id
    }
}

impl Eq for QueuedTask {}

impl PartialOrd for QueuedTask {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for QueuedTask {
    fn cmp(&self, other: &Self) -> Ordering {
        self.priority
            .cmp(&other.priority)
            .then_with(|| other.enqueued_at.cmp(&self.enqueued_at))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CircuitState {
    Closed,
    Open { until: Instant },
    HalfOpen,
}

pub struct CircuitBreaker {
    state: Mutex<CircuitState>,
    failure_count: Mutex<u32>,
    config: CircuitBreakerConfig,
}

impl CircuitBreaker {
    pub fn new(config: CircuitBreakerConfig) -> Self {
        Self {
            state: Mutex::new(CircuitState::Closed),
            failure_count: Mutex::new(0),
            config,
        }
    }

    pub fn state(&self) -> CircuitState {
        let mut state = self.state.lock();
        if let CircuitState::Open { until } = *state {
            if Instant::now() >= until {
                *state = CircuitState::HalfOpen;
            }
        }
        *state
    }

    pub fn is_available(&self) -> bool {
        !matches!(self.state(), CircuitState::Open { .. })
    }

    pub fn record_success(&self) {
        *self.failure_count.lock() = 0;
        *self.state.lock() = CircuitState::Closed;
    }

    pub fn record_failure(&self) {
        let mut count = self.failure_count.lock();
        *count += 1;
        if *count >= self.config.failure_threshold {
            let until = Instant::now() + Duration::from_secs(self.config.recovery_timeout_secs);
            *self.state.lock() = CircuitState::Open { until };
        }
    }

    pub fn failure_count(&self) -> u32 {
        *self.failure_count.lock()
    }
}

/// Local task queue for THIS node's concurrency management.
///
/// This is a **Layer 2 (node) concern**: manages how many tasks this node runs concurrently,
/// applies per-agent limits, and implements circuit breakers for failing LLM providers.
/// Cross-node task distribution and routing is handled by the coordination layer (Layer 3).
/// When the scheduler returns backpressure (HTTP 429), the router should try another node.
pub struct TaskScheduler {
    queue: Mutex<BinaryHeap<QueuedTask>>,
    max_queue_depth: usize,
    per_agent_limit: usize,
    agent_counts: Mutex<HashMap<String, usize>>,
    concurrency: Arc<Semaphore>,
    circuit_breakers: Mutex<HashMap<String, Arc<CircuitBreaker>>>,
    default_cb_config: CircuitBreakerConfig,
    halted: AtomicBool,
    frozen_agents: Mutex<HashSet<String>>,
    cancelled_tasks: Mutex<HashSet<[u8; 32]>>,
}

impl TaskScheduler {
    pub fn new(
        max_queue_depth: usize,
        per_agent_limit: usize,
        max_workers: usize,
        cb_config: CircuitBreakerConfig,
    ) -> Self {
        Self {
            queue: Mutex::new(BinaryHeap::new()),
            max_queue_depth,
            per_agent_limit,
            agent_counts: Mutex::new(HashMap::new()),
            concurrency: Arc::new(Semaphore::new(max_workers)),
            circuit_breakers: Mutex::new(HashMap::new()),
            default_cb_config: cb_config,
            halted: AtomicBool::new(false),
            frozen_agents: Mutex::new(HashSet::new()),
            cancelled_tasks: Mutex::new(HashSet::new()),
        }
    }

    /// Enqueue a task. Returns Err if backpressure limit reached or circuit open.
    pub fn enqueue(&self, task: QueuedTask) -> Result<(), SchedulerError> {
        if self.halted.load(AtomicOrdering::Relaxed) {
            return Err(SchedulerError::NodeHalted);
        }

        if self.frozen_agents.lock().contains(&task.request.agent) {
            return Err(SchedulerError::AgentFrozen {
                agent: task.request.agent.clone(),
            });
        }

        let provider = &task.request.provider.provider_type;
        let cb = self.get_or_create_breaker(provider);
        if !cb.is_available() {
            return Err(SchedulerError::CircuitOpen {
                provider: provider.clone(),
            });
        }

        let mut queue = self.queue.lock();
        if queue.len() >= self.max_queue_depth {
            return Err(SchedulerError::QueueFull {
                depth: self.max_queue_depth,
            });
        }

        let mut counts = self.agent_counts.lock();
        let count = counts.entry(task.request.agent.clone()).or_insert(0);
        if *count >= self.per_agent_limit {
            return Err(SchedulerError::AgentLimitReached {
                agent: task.request.agent.clone(),
                limit: self.per_agent_limit,
            });
        }
        *count += 1;
        queue.push(task);
        Ok(())
    }

    pub fn dequeue(&self) -> Option<QueuedTask> {
        let mut queue = self.queue.lock();
        let task = queue.pop()?;
        let mut counts = self.agent_counts.lock();
        if let Some(count) = counts.get_mut(&task.request.agent) {
            *count = count.saturating_sub(1);
        }
        Some(task)
    }

    pub fn queue_depth(&self) -> usize {
        self.queue.lock().len()
    }

    pub fn concurrency_semaphore(&self) -> Arc<Semaphore> {
        self.concurrency.clone()
    }

    pub fn get_or_create_breaker(&self, provider: &str) -> Arc<CircuitBreaker> {
        let mut breakers = self.circuit_breakers.lock();
        breakers
            .entry(provider.to_string())
            .or_insert_with(|| Arc::new(CircuitBreaker::new(self.default_cb_config.clone())))
            .clone()
    }

    pub fn record_provider_success(&self, provider: &str) {
        self.get_or_create_breaker(provider).record_success();
    }

    pub fn record_provider_failure(&self, provider: &str) {
        self.get_or_create_breaker(provider).record_failure();
    }

    pub fn halt(&self) {
        self.halted.store(true, AtomicOrdering::Relaxed);
        tracing::warn!("Node HALTED: rejecting all new tasks");
    }

    pub fn resume(&self) {
        self.halted.store(false, AtomicOrdering::Relaxed);
        tracing::info!("Node resumed: accepting tasks again");
    }

    pub fn is_halted(&self) -> bool {
        self.halted.load(AtomicOrdering::Relaxed)
    }

    pub fn freeze_agent(&self, agent: &str) {
        self.frozen_agents.lock().insert(agent.to_string());
        tracing::warn!(agent, "Agent FROZEN: rejecting new tasks for this agent");
    }

    pub fn unfreeze_agent(&self, agent: &str) {
        self.frozen_agents.lock().remove(agent);
        tracing::info!(agent, "Agent unfrozen");
    }

    pub fn is_agent_frozen(&self, agent: &str) -> bool {
        self.frozen_agents.lock().contains(agent)
    }

    pub fn cancel_task(&self, task_id: &[u8; 32]) {
        self.cancelled_tasks.lock().insert(*task_id);
    }

    pub fn is_task_cancelled(&self, task_id: &[u8; 32]) -> bool {
        self.cancelled_tasks.lock().contains(task_id)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SchedulerError {
    #[error("Queue full: max depth {depth}")]
    QueueFull { depth: usize },

    #[error("Agent limit reached: {agent} (max {limit})")]
    AgentLimitReached { agent: String, limit: usize },

    #[error("Circuit open for provider: {provider}")]
    CircuitOpen { provider: String },

    #[error("Node is halted")]
    NodeHalted,

    #[error("Agent '{agent}' is frozen")]
    AgentFrozen { agent: String },
}

impl SchedulerError {
    pub fn status_code(&self) -> u16 {
        match self {
            Self::QueueFull { .. } | Self::AgentLimitReached { .. } => 429,
            Self::CircuitOpen { .. } => 503,
            Self::NodeHalted => 503,
            Self::AgentFrozen { .. } => 403,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ProviderSpec;

    fn make_request(agent: &str, provider: &str) -> ExecuteRequest {
        ExecuteRequest {
            agent: agent.into(),
            intent: "test".into(),
            inputs: serde_json::json!({}),
            provider: ProviderSpec {
                provider_type: provider.into(),
                model: "gpt-4o".into(),
                api_key: "key".into(),
                base_url: None,
            },
            idempotency_key: None,
        }
    }

    fn default_scheduler() -> TaskScheduler {
        TaskScheduler::new(10, 5, 4, CircuitBreakerConfig::default())
    }

    #[test]
    fn enqueue_dequeue_fifo_within_same_priority() {
        let sched = default_scheduler();
        let t1 = QueuedTask {
            task_id: TaskId::new([1u8; 32]),
            request: make_request("a", "openai"),
            priority: Priority::Normal,
            enqueued_at: Instant::now(),
        };
        std::thread::sleep(Duration::from_millis(1));
        let t2 = QueuedTask {
            task_id: TaskId::new([2u8; 32]),
            request: make_request("a", "openai"),
            priority: Priority::Normal,
            enqueued_at: Instant::now(),
        };
        sched.enqueue(t1).unwrap();
        sched.enqueue(t2).unwrap();

        let d1 = sched.dequeue().unwrap();
        assert_eq!(d1.task_id, TaskId::new([1u8; 32]));
    }

    #[test]
    fn high_priority_dequeued_first() {
        let sched = default_scheduler();
        let low = QueuedTask {
            task_id: TaskId::new([1u8; 32]),
            request: make_request("a", "openai"),
            priority: Priority::Low,
            enqueued_at: Instant::now(),
        };
        let high = QueuedTask {
            task_id: TaskId::new([2u8; 32]),
            request: make_request("a", "openai"),
            priority: Priority::High,
            enqueued_at: Instant::now(),
        };
        sched.enqueue(low).unwrap();
        sched.enqueue(high).unwrap();

        let d = sched.dequeue().unwrap();
        assert_eq!(d.task_id, TaskId::new([2u8; 32]));
    }

    #[test]
    fn queue_full_rejects() {
        let sched = TaskScheduler::new(2, 10, 4, CircuitBreakerConfig::default());
        sched
            .enqueue(QueuedTask {
                task_id: TaskId::new([1u8; 32]),
                request: make_request("a", "openai"),
                priority: Priority::Normal,
                enqueued_at: Instant::now(),
            })
            .unwrap();
        sched
            .enqueue(QueuedTask {
                task_id: TaskId::new([2u8; 32]),
                request: make_request("a", "openai"),
                priority: Priority::Normal,
                enqueued_at: Instant::now(),
            })
            .unwrap();
        let err = sched
            .enqueue(QueuedTask {
                task_id: TaskId::new([3u8; 32]),
                request: make_request("a", "openai"),
                priority: Priority::Normal,
                enqueued_at: Instant::now(),
            })
            .unwrap_err();
        assert_eq!(err.status_code(), 429);
    }

    #[test]
    fn agent_limit_enforced() {
        let sched = TaskScheduler::new(100, 1, 4, CircuitBreakerConfig::default());
        sched
            .enqueue(QueuedTask {
                task_id: TaskId::new([1u8; 32]),
                request: make_request("agent-a", "openai"),
                priority: Priority::Normal,
                enqueued_at: Instant::now(),
            })
            .unwrap();
        let err = sched
            .enqueue(QueuedTask {
                task_id: TaskId::new([2u8; 32]),
                request: make_request("agent-a", "openai"),
                priority: Priority::Normal,
                enqueued_at: Instant::now(),
            })
            .unwrap_err();
        assert!(matches!(err, SchedulerError::AgentLimitReached { .. }));

        sched
            .enqueue(QueuedTask {
                task_id: TaskId::new([3u8; 32]),
                request: make_request("agent-b", "openai"),
                priority: Priority::Normal,
                enqueued_at: Instant::now(),
            })
            .unwrap();
    }

    #[test]
    fn circuit_breaker_trips_after_threshold() {
        let cb = CircuitBreaker::new(CircuitBreakerConfig {
            failure_threshold: 3,
            recovery_timeout_secs: 60,
        });
        assert!(cb.is_available());
        cb.record_failure();
        cb.record_failure();
        assert!(cb.is_available());
        cb.record_failure();
        assert!(!cb.is_available());
    }

    #[test]
    fn circuit_breaker_resets_on_success() {
        let cb = CircuitBreaker::new(CircuitBreakerConfig {
            failure_threshold: 2,
            recovery_timeout_secs: 60,
        });
        cb.record_failure();
        cb.record_success();
        assert_eq!(cb.failure_count(), 0);
        cb.record_failure();
        assert!(cb.is_available());
    }

    #[test]
    fn circuit_breaker_recovers_after_timeout() {
        let cb = CircuitBreaker::new(CircuitBreakerConfig {
            failure_threshold: 1,
            recovery_timeout_secs: 60,
        });
        cb.record_failure();
        assert!(!cb.is_available());

        // Force the `until` instant to be in the past so the breaker transitions to HalfOpen.
        *cb.state.lock() = CircuitState::Open {
            until: Instant::now() - Duration::from_secs(1),
        };
        assert!(cb.is_available());
        assert!(matches!(cb.state(), CircuitState::HalfOpen));
    }

    #[test]
    fn scheduler_with_open_circuit_rejects() {
        let sched = TaskScheduler::new(
            100,
            10,
            4,
            CircuitBreakerConfig {
                failure_threshold: 1,
                recovery_timeout_secs: 60,
            },
        );
        sched.record_provider_failure("openai");
        let err = sched
            .enqueue(QueuedTask {
                task_id: TaskId::new([1u8; 32]),
                request: make_request("a", "openai"),
                priority: Priority::Normal,
                enqueued_at: Instant::now(),
            })
            .unwrap_err();
        assert!(matches!(err, SchedulerError::CircuitOpen { .. }));
        assert_eq!(err.status_code(), 503);
    }

    #[test]
    fn queue_depth_tracking() {
        let sched = default_scheduler();
        assert_eq!(sched.queue_depth(), 0);
        sched
            .enqueue(QueuedTask {
                task_id: TaskId::new([1u8; 32]),
                request: make_request("a", "openai"),
                priority: Priority::Normal,
                enqueued_at: Instant::now(),
            })
            .unwrap();
        assert_eq!(sched.queue_depth(), 1);
        sched.dequeue();
        assert_eq!(sched.queue_depth(), 0);
    }

    #[test]
    fn dequeue_empty_returns_none() {
        let sched = default_scheduler();
        assert!(sched.dequeue().is_none());
    }
}
