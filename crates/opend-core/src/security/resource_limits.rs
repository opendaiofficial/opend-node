use std::sync::atomic::{AtomicU32, Ordering};

use crate::config::PolicyConfig;
use crate::error::NodeError;

pub struct ResourceLimits {
    max_tool_calls: u32,
    max_llm_calls: u32,
    tool_calls: AtomicU32,
    llm_calls: AtomicU32,
}

impl ResourceLimits {
    pub fn from_policy(policy: &PolicyConfig) -> Self {
        Self {
            max_tool_calls: policy.max_tool_calls,
            max_llm_calls: policy.max_llm_calls,
            tool_calls: AtomicU32::new(0),
            llm_calls: AtomicU32::new(0),
        }
    }

    pub fn check_tool_budget(&self) -> Result<(), NodeError> {
        let current = self.tool_calls.fetch_add(1, Ordering::Relaxed);
        if current >= self.max_tool_calls {
            return Err(NodeError::BudgetExceeded {
                limit: format!("max_tool_calls={}", self.max_tool_calls),
            });
        }
        Ok(())
    }

    pub fn check_llm_budget(&self) -> Result<(), NodeError> {
        let current = self.llm_calls.fetch_add(1, Ordering::Relaxed);
        if current >= self.max_llm_calls {
            return Err(NodeError::BudgetExceeded {
                limit: format!("max_llm_calls={}", self.max_llm_calls),
            });
        }
        Ok(())
    }

    pub fn tool_calls_used(&self) -> u32 {
        self.tool_calls.load(Ordering::Relaxed)
    }

    pub fn llm_calls_used(&self) -> u32 {
        self.llm_calls.load(Ordering::Relaxed)
    }
}
