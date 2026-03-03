use opend_engine::providers::Provider;

use crate::security::credential_guard::CredentialGuard;

use super::openai_provider::OpenAiCompatibleProvider;

/// Factory: create a `dyn Provider` from per-request credentials.
/// The provider instance holds the API key only for the duration of the task.
pub fn create_provider_from_spec(guard: &CredentialGuard) -> anyhow::Result<Box<dyn Provider>> {
    Ok(Box::new(OpenAiCompatibleProvider::new(
        guard.api_key().to_string(),
        guard.model().to_string(),
        guard.base_url().map(String::from),
    )))
}
