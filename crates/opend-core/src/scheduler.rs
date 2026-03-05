use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use tokio::sync::Semaphore;

use crate::config::CircuitBreakerConfig;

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

/// Manages concurrency, circuit breakers, and admin controls for the execution node.
///
/// The semaphore + HTTP 429 backpressure model is the correct approach for an
/// open execution node: dApps retry or the router picks another node.
pub struct TaskScheduler {
    max_queue_depth: usize,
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
        max_workers: usize,
        cb_config: CircuitBreakerConfig,
    ) -> Self {
        Self {
            max_queue_depth,
            concurrency: Arc::new(Semaphore::new(max_workers)),
            circuit_breakers: Mutex::new(HashMap::new()),
            default_cb_config: cb_config,
            halted: AtomicBool::new(false),
            frozen_agents: Mutex::new(HashSet::new()),
            cancelled_tasks: Mutex::new(HashSet::new()),
        }
    }

    pub fn queue_depth(&self) -> usize {
        let available = self.concurrency.available_permits();
        let total = self.max_queue_depth;
        total.saturating_sub(available)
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
            Self::CircuitOpen { .. } | Self::NodeHalted => 503,
            Self::AgentFrozen { .. } => 403,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_scheduler() -> TaskScheduler {
        TaskScheduler::new(100, 4, CircuitBreakerConfig::default())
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

        *cb.state.lock() = CircuitState::Open {
            until: Instant::now() - Duration::from_secs(1),
        };
        assert!(cb.is_available());
        assert!(matches!(cb.state(), CircuitState::HalfOpen));
    }

    #[test]
    fn scheduler_with_open_circuit() {
        let sched = TaskScheduler::new(
            100,
            4,
            CircuitBreakerConfig {
                failure_threshold: 1,
                recovery_timeout_secs: 60,
            },
        );
        sched.record_provider_failure("openai");
        let cb = sched.get_or_create_breaker("openai");
        assert!(!cb.is_available());
    }

    #[test]
    fn halt_and_resume() {
        let sched = default_scheduler();
        assert!(!sched.is_halted());
        sched.halt();
        assert!(sched.is_halted());
        sched.resume();
        assert!(!sched.is_halted());
    }

    #[test]
    fn freeze_and_unfreeze_agent() {
        let sched = default_scheduler();
        assert!(!sched.is_agent_frozen("agent-a"));
        sched.freeze_agent("agent-a");
        assert!(sched.is_agent_frozen("agent-a"));
        assert!(!sched.is_agent_frozen("agent-b"));
        sched.unfreeze_agent("agent-a");
        assert!(!sched.is_agent_frozen("agent-a"));
    }

    #[test]
    fn cancel_task_tracking() {
        let sched = default_scheduler();
        let task_id = [42u8; 32];
        assert!(!sched.is_task_cancelled(&task_id));
        sched.cancel_task(&task_id);
        assert!(sched.is_task_cancelled(&task_id));
    }
}
