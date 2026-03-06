use std::net::IpAddr;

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

        if is_private_or_internal(&domain) {
            return Err(format!(
                "Domain '{domain}' resolves to a private/internal address (SSRF protection)"
            ));
        }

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

pub fn is_private_or_internal(domain: &str) -> bool {
    if let Ok(ip) = domain.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.octets()[0] == 169 && v4.octets()[1] == 254
                    || v4.is_unspecified()
            }
            IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified(),
        };
    }
    domain == "localhost"
        || domain.ends_with(".local")
        || domain.ends_with(".internal")
}

pub fn extract_domain(url: &str) -> String {
    let url = url.trim();
    let without_scheme = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let host_port = without_scheme
        .split('/')
        .next()
        .unwrap_or(without_scheme);
    // Handle IPv6 bracket notation: [::1]:port -> ::1
    if let Some(bracketed) = host_port.strip_prefix('[') {
        return bracketed
            .split(']')
            .next()
            .unwrap_or(bracketed)
            .to_lowercase();
    }
    host_port
        .split(':')
        .next()
        .unwrap_or(host_port)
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

    #[test]
    fn ssrf_blocks_private_ips() {
        let filter = DomainFilter::from_policy(&PolicyConfig::default());
        assert!(filter.check("http://127.0.0.1/admin").is_err());
        assert!(filter.check("http://10.0.0.1/secrets").is_err());
        assert!(filter.check("http://192.168.1.1/").is_err());
        assert!(filter.check("http://172.16.0.1/").is_err());
        assert!(filter.check("http://169.254.169.254/latest/meta-data/").is_err());
        assert!(filter.check("http://0.0.0.0/").is_err());
        assert!(filter.check("http://localhost:8080/").is_err());
        assert!(filter.check("http://[::1]/").is_err());
    }
}
