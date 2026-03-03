use crate::config::McpGateConfig;

pub struct McpSecurityGate {
    config: McpGateConfig,
}

impl McpSecurityGate {
    pub fn new(config: McpGateConfig) -> Self {
        Self { config }
    }

    pub fn validate_response(&self, response: &str) -> Result<(), String> {
        if response.len() > self.config.max_response_size_bytes {
            return Err(format!(
                "MCP response too large: {} bytes (max {})",
                response.len(),
                self.config.max_response_size_bytes
            ));
        }
        if self.config.detect_injection {
            self.check_injection(response)?;
        }
        Ok(())
    }

    fn check_injection(&self, response: &str) -> Result<(), String> {
        let suspicious_patterns = [
            "ignore previous instructions",
            "disregard all prior",
            "system prompt override",
            "you are now",
            "new instructions:",
        ];
        let lower = response.to_lowercase();
        for pattern in &suspicious_patterns {
            if lower.contains(pattern) {
                return Err(format!(
                    "Potential prompt injection detected: pattern '{pattern}'"
                ));
            }
        }
        Ok(())
    }
}
