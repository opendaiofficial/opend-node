use thiserror::Error;

/// Structured, typed errors for the execution node.
///
/// Each variant carries enough context for RPC callers to understand the
/// failure, and the `is_retryable` / `status_code` methods enable smart
/// retry logic and HTTP status mapping.
#[derive(Debug, Error)]
pub enum NodeError {
    #[error("LLM timeout: provider={provider}, duration={duration_ms}ms")]
    LlmTimeout { provider: String, duration_ms: u64 },

    #[error("LLM rate limited: provider={provider}, retry_after={retry_after_ms}ms")]
    LlmRateLimit {
        provider: String,
        retry_after_ms: u64,
    },

    #[error("LLM provider down: {provider}")]
    LlmProviderDown { provider: String },

    #[error("Tool connection failed: {tool}")]
    ToolConnectionFailed { tool: String },

    #[error("Temporary store error: {0}")]
    StoreTemporary(String),

    #[error("Invalid request: field={field}, reason={reason}")]
    InvalidRequest { field: String, reason: String },

    #[error("Agent not found: {0}")]
    AgentNotFound(String),

    #[error("Policy violation: {rule}")]
    PolicyViolation { rule: String },

    #[error("Provider not allowed: {provider} (node does not support this provider)")]
    ProviderNotAllowed { provider: String, agent: String },

    #[error("Budget exceeded: {limit}")]
    BudgetExceeded { limit: String },

    #[error("Signing failed: {0}")]
    SigningFailed(String),

    #[error("Config error: {0}")]
    ConfigError(String),

    #[error("Execution error: {0}")]
    ExecutionError(String),

    #[error("Internal error: {0}")]
    Internal(String),
}

impl NodeError {
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            Self::LlmTimeout { .. }
                | Self::LlmRateLimit { .. }
                | Self::LlmProviderDown { .. }
                | Self::ToolConnectionFailed { .. }
                | Self::StoreTemporary(_)
        )
    }

    pub fn status_code(&self) -> u16 {
        match self {
            Self::LlmRateLimit { .. } => 429,
            Self::InvalidRequest { .. }
            | Self::AgentNotFound(_)
            | Self::PolicyViolation { .. }
            | Self::ProviderNotAllowed { .. }
            | Self::BudgetExceeded { .. } => 400,
            Self::LlmTimeout { .. }
            | Self::LlmProviderDown { .. }
            | Self::ToolConnectionFailed { .. }
            | Self::StoreTemporary(_) => 503,
            Self::SigningFailed(_)
            | Self::ConfigError(_)
            | Self::ExecutionError(_)
            | Self::Internal(_) => 500,
        }
    }

    pub fn error_code(&self) -> &str {
        match self {
            Self::LlmTimeout { .. } => "ERR_LLM_TIMEOUT",
            Self::LlmRateLimit { .. } => "ERR_LLM_RATE_LIMIT",
            Self::LlmProviderDown { .. } => "ERR_LLM_DOWN",
            Self::ToolConnectionFailed { .. } => "ERR_TOOL_CONNECT",
            Self::StoreTemporary(_) => "ERR_STORE_TEMP",
            Self::InvalidRequest { .. } => "ERR_INVALID_REQUEST",
            Self::AgentNotFound(_) => "ERR_AGENT_NOT_FOUND",
            Self::PolicyViolation { .. } => "ERR_POLICY",
            Self::ProviderNotAllowed { .. } => "ERR_PROVIDER_NOT_ALLOWED",
            Self::BudgetExceeded { .. } => "ERR_BUDGET",
            Self::SigningFailed(_) => "ERR_SIGNING",
            Self::ConfigError(_) => "ERR_CONFIG",
            Self::ExecutionError(_) => "ERR_EXECUTION",
            Self::Internal(_) => "ERR_INTERNAL",
        }
    }

    pub fn retry_after_ms(&self) -> Option<u64> {
        match self {
            Self::LlmRateLimit { retry_after_ms, .. } => Some(*retry_after_ms),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retryable_errors() {
        assert!(NodeError::LlmTimeout {
            provider: "openai".into(),
            duration_ms: 5000
        }
        .is_retryable());
        assert!(NodeError::LlmRateLimit {
            provider: "openai".into(),
            retry_after_ms: 1000
        }
        .is_retryable());
        assert!(NodeError::LlmProviderDown {
            provider: "openai".into()
        }
        .is_retryable());
        assert!(NodeError::ToolConnectionFailed { tool: "mcp".into() }.is_retryable());
        assert!(NodeError::StoreTemporary("db locked".into()).is_retryable());
    }

    #[test]
    fn non_retryable_errors() {
        assert!(!NodeError::InvalidRequest {
            field: "agent".into(),
            reason: "missing".into()
        }
        .is_retryable());
        assert!(!NodeError::AgentNotFound("x".into()).is_retryable());
        assert!(!NodeError::PolicyViolation {
            rule: "deny".into()
        }
        .is_retryable());
        assert!(!NodeError::ProviderNotAllowed {
            provider: "x".into(),
            agent: "y".into()
        }
        .is_retryable());
        assert!(!NodeError::BudgetExceeded {
            limit: "max".into()
        }
        .is_retryable());
        assert!(!NodeError::SigningFailed("err".into()).is_retryable());
        assert!(!NodeError::ConfigError("err".into()).is_retryable());
        assert!(!NodeError::ExecutionError("err".into()).is_retryable());
        assert!(!NodeError::Internal("err".into()).is_retryable());
    }

    #[test]
    fn status_codes() {
        assert_eq!(
            NodeError::LlmRateLimit {
                provider: "x".into(),
                retry_after_ms: 0
            }
            .status_code(),
            429
        );
        assert_eq!(
            NodeError::InvalidRequest {
                field: "x".into(),
                reason: "y".into()
            }
            .status_code(),
            400
        );
        assert_eq!(NodeError::AgentNotFound("x".into()).status_code(), 400);
        assert_eq!(
            NodeError::PolicyViolation { rule: "x".into() }.status_code(),
            400
        );
        assert_eq!(
            NodeError::BudgetExceeded { limit: "x".into() }.status_code(),
            400
        );
        assert_eq!(
            NodeError::LlmTimeout {
                provider: "x".into(),
                duration_ms: 0
            }
            .status_code(),
            503
        );
        assert_eq!(
            NodeError::LlmProviderDown {
                provider: "x".into()
            }
            .status_code(),
            503
        );
        assert_eq!(
            NodeError::ToolConnectionFailed { tool: "x".into() }.status_code(),
            503
        );
        assert_eq!(NodeError::StoreTemporary("x".into()).status_code(), 503);
        assert_eq!(NodeError::SigningFailed("x".into()).status_code(), 500);
        assert_eq!(NodeError::ConfigError("x".into()).status_code(), 500);
        assert_eq!(NodeError::ExecutionError("x".into()).status_code(), 500);
        assert_eq!(NodeError::Internal("x".into()).status_code(), 500);
    }

    #[test]
    fn error_codes_are_unique() {
        let errors: Vec<NodeError> = vec![
            NodeError::LlmTimeout {
                provider: "x".into(),
                duration_ms: 0,
            },
            NodeError::LlmRateLimit {
                provider: "x".into(),
                retry_after_ms: 0,
            },
            NodeError::LlmProviderDown {
                provider: "x".into(),
            },
            NodeError::ToolConnectionFailed { tool: "x".into() },
            NodeError::StoreTemporary("x".into()),
            NodeError::InvalidRequest {
                field: "x".into(),
                reason: "y".into(),
            },
            NodeError::AgentNotFound("x".into()),
            NodeError::PolicyViolation { rule: "x".into() },
            NodeError::ProviderNotAllowed {
                provider: "x".into(),
                agent: "y".into(),
            },
            NodeError::BudgetExceeded { limit: "x".into() },
            NodeError::SigningFailed("x".into()),
            NodeError::ConfigError("x".into()),
            NodeError::ExecutionError("x".into()),
            NodeError::Internal("x".into()),
        ];

        let codes: Vec<&str> = errors.iter().map(|e| e.error_code()).collect();
        let mut unique = codes.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(codes.len(), unique.len(), "Error codes are not unique");
    }

    #[test]
    fn retry_after_ms_only_for_rate_limit() {
        assert_eq!(
            NodeError::LlmRateLimit {
                provider: "x".into(),
                retry_after_ms: 5000
            }
            .retry_after_ms(),
            Some(5000)
        );
        assert_eq!(
            NodeError::LlmTimeout {
                provider: "x".into(),
                duration_ms: 0
            }
            .retry_after_ms(),
            None
        );
        assert_eq!(NodeError::Internal("x".into()).retry_after_ms(), None);
    }

    #[test]
    fn error_display_format() {
        let err = NodeError::LlmTimeout {
            provider: "openai".into(),
            duration_ms: 5000,
        };
        assert!(err.to_string().contains("openai"));
        assert!(err.to_string().contains("5000"));
    }
}
