use crate::config::PolicyConfig;

/// Enforces per-agent domain allowlist/blocklist for outbound network calls.
pub struct DomainFilter {
    allowed: Vec<String>,
    blocked: Vec<String>,
}

impl DomainFilter {
    pub fn from_policy(policy: &PolicyConfig) -> Self {
        Self {
            allowed: policy.allowed_domains.clone(),
            blocked: policy.blocked_domains.clone(),
        }
    }

    /// Check if a domain/URL is permitted. Returns Err with reason if blocked.
    pub fn check(&self, url: &str) -> Result<(), String> {
        let domain = extract_domain(url);

        for pattern in &self.blocked {
            if domain_matches(&domain, pattern) {
                return Err(format!("Domain '{domain}' is blocked by policy"));
            }
        }

        if !self.allowed.is_empty() {
            let allowed = self.allowed.iter().any(|p| domain_matches(&domain, p));
            if !allowed {
                return Err(format!("Domain '{domain}' is not in the allowlist"));
            }
        }

        Ok(())
    }
}

fn extract_domain(url: &str) -> String {
    let url = url.trim();
    let without_scheme = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    without_scheme
        .split('/')
        .next()
        .unwrap_or(without_scheme)
        .split(':')
        .next()
        .unwrap_or(without_scheme)
        .to_lowercase()
}

fn domain_matches(domain: &str, pattern: &str) -> bool {
    let pattern = pattern.to_lowercase();
    if pattern.starts_with("*.") {
        let suffix = &pattern[1..];
        domain.ends_with(&suffix) || domain == &pattern[2..]
    } else {
        domain == pattern
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_domain_from_url() {
        assert_eq!(
            extract_domain("https://api.example.com/v1/chat"),
            "api.example.com"
        );
        assert_eq!(extract_domain("http://localhost:3000/tools"), "localhost");
        assert_eq!(extract_domain("example.com"), "example.com");
    }

    #[test]
    fn allowlist_permits_listed_domain() {
        let policy = PolicyConfig {
            allowed_domains: vec!["api.openai.com".into(), "*.anthropic.com".into()],
            ..PolicyConfig::default()
        };
        let filter = DomainFilter::from_policy(&policy);
        assert!(filter.check("https://api.openai.com/v1/chat").is_ok());
        assert!(filter
            .check("https://api.anthropic.com/v1/messages")
            .is_ok());
        assert!(filter.check("https://evil.com/steal").is_err());
    }

    #[test]
    fn blocklist_blocks_domain() {
        let policy = PolicyConfig {
            blocked_domains: vec!["evil.com".into(), "*.malware.org".into()],
            ..PolicyConfig::default()
        };
        let filter = DomainFilter::from_policy(&policy);
        assert!(filter.check("https://evil.com/hack").is_err());
        assert!(filter.check("https://sub.malware.org/payload").is_err());
        assert!(filter.check("https://safe.example.com").is_ok());
    }

    #[test]
    fn empty_allowlist_allows_all() {
        let filter = DomainFilter::from_policy(&PolicyConfig::default());
        assert!(filter.check("https://anything.com").is_ok());
    }

    #[test]
    fn blocklist_takes_precedence() {
        let policy = PolicyConfig {
            allowed_domains: vec!["*.example.com".into()],
            blocked_domains: vec!["evil.example.com".into()],
            ..PolicyConfig::default()
        };
        let filter = DomainFilter::from_policy(&policy);
        assert!(filter.check("https://safe.example.com").is_ok());
        assert!(filter.check("https://evil.example.com").is_err());
    }
}
