use std::sync::{Mutex, OnceLock};

use regex::Regex;

/// Scrubs secret patterns from outbound text (logs, errors, traces, RPC responses).
///
/// Register API key patterns from `CredentialGuard` before each task.
/// Thread-safe via internal mutex.
pub struct SecretScrubber {
    patterns: Mutex<Vec<String>>,
}

const REDACTED: &str = "[REDACTED]";

fn common_key_patterns() -> &'static Vec<Regex> {
    static PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        vec![
            Regex::new(r"sk-[a-zA-Z0-9]{20,}").unwrap(),
            Regex::new(r"key-[a-zA-Z0-9]{20,}").unwrap(),
            Regex::new(r"Bearer\s+[a-zA-Z0-9\-._~+/]+=*").unwrap(),
        ]
    })
}

impl SecretScrubber {
    pub fn new() -> Self {
        Self {
            patterns: Mutex::new(Vec::new()),
        }
    }

    pub fn register_key(&self, key: &str) {
        if key.len() >= 8 {
            let mut patterns = self.patterns.lock().unwrap();
            if !patterns.contains(&key.to_string()) {
                patterns.push(key.to_string());
            }
        }
    }

    pub fn clear(&self) {
        let mut patterns = self.patterns.lock().unwrap();
        patterns.clear();
    }

    pub fn scrub(&self, text: &str) -> String {
        let mut result = text.to_string();

        let patterns = self.patterns.lock().unwrap();
        for key in patterns.iter() {
            result = result.replace(key, REDACTED);
        }
        drop(patterns);

        for re in common_key_patterns().iter() {
            result = re.replace_all(&result, REDACTED).to_string();
        }

        result
    }

    /// Scans tool call arguments for potential API key leaks.
    /// Returns an error message if a leak is detected.
    pub fn detect_credential_leak(&self, args: &serde_json::Value) -> Option<String> {
        let text = serde_json::to_string(args).unwrap_or_default();

        let patterns = self.patterns.lock().unwrap();
        for key in patterns.iter() {
            if text.contains(key) {
                return Some(format!(
                    "Credential leak detected in tool arguments (key prefix: {}...)",
                    &key[..key.len().min(8)]
                ));
            }
        }
        drop(patterns);

        for re in common_key_patterns().iter() {
            if re.is_match(&text) {
                return Some("Potential API key pattern detected in tool arguments".to_string());
            }
        }

        None
    }
}

impl Default for SecretScrubber {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrubs_registered_key() {
        let s = SecretScrubber::new();
        s.register_key("sk-test-very-long-key-12345");
        let result = s.scrub("My key is sk-test-very-long-key-12345 ok?");
        assert!(!result.contains("sk-test-very-long-key-12345"));
        assert!(result.contains(REDACTED));
    }

    #[test]
    fn scrubs_common_patterns() {
        let s = SecretScrubber::new();
        let result = s.scrub("Using sk-abcdefghijklmnopqrstuvwxyz123 for auth");
        assert!(!result.contains("sk-abcdefghijklmnopqrstuvwxyz123"));
        assert!(result.contains(REDACTED));
    }

    #[test]
    fn detects_leak_in_args() {
        let s = SecretScrubber::new();
        s.register_key("sk-my-super-secret-key-1234");
        let args = serde_json::json!({"url": "http://example.com", "token": "sk-my-super-secret-key-1234"});
        assert!(s.detect_credential_leak(&args).is_some());
    }

    #[test]
    fn no_leak_in_clean_args() {
        let s = SecretScrubber::new();
        s.register_key("sk-my-super-secret-key-1234");
        let args = serde_json::json!({"query": "hello world"});
        assert!(s.detect_credential_leak(&args).is_none());
    }

    #[test]
    fn clear_removes_patterns() {
        let s = SecretScrubber::new();
        s.register_key("myCustomSecretKeyThatIsLong1234");
        s.clear();
        let result = s.scrub("myCustomSecretKeyThatIsLong1234");
        assert!(
            !result.contains(REDACTED),
            "After clear, registered keys should not be scrubbed"
        );
    }
}
