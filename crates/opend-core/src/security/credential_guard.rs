use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::types::ProviderSpec;

#[derive(Zeroize, ZeroizeOnDrop)]
pub struct CredentialGuard {
    api_key: String,
    provider_type: String,
    model: String,
    #[zeroize(skip)]
    base_url: Option<String>,
}

impl CredentialGuard {
    pub fn from_request(spec: &ProviderSpec) -> Self {
        Self {
            api_key: spec.api_key.clone(),
            provider_type: spec.provider_type.clone(),
            model: spec.model.clone(),
            base_url: spec.base_url.clone(),
        }
    }

    pub fn provider_type(&self) -> &str {
        &self.provider_type
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn api_key(&self) -> &str {
        &self.api_key
    }

    pub fn base_url(&self) -> Option<&str> {
        self.base_url.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credential_guard_from_request() {
        let spec = ProviderSpec {
            provider_type: "openai".into(),
            model: "gpt-4o".into(),
            api_key: "sk-test-key-12345".into(),
            base_url: None,
        };
        let guard = CredentialGuard::from_request(&spec);
        assert_eq!(guard.provider_type(), "openai");
        assert_eq!(guard.model(), "gpt-4o");
        assert_eq!(guard.api_key(), "sk-test-key-12345");
    }
}
