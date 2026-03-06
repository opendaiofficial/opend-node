use opend_engine::providers::Provider;

use crate::security::credential_guard::CredentialGuard;

use super::anthropic_provider::AnthropicProvider;
use super::gemini_provider::GeminiProvider;
use super::openai_provider::OpenAiCompatibleProvider;

const DEFAULT_OPENAI_BASE: &str = "https://api.openai.com/v1";
const DEFAULT_MISTRAL_BASE: &str = "https://api.mistral.ai/v1";
const DEFAULT_DEEPSEEK_BASE: &str = "https://api.deepseek.com/v1";
const DEFAULT_GROQ_BASE: &str = "https://api.groq.com/openai/v1";
const DEFAULT_COHERE_BASE: &str = "https://api.cohere.ai/compatibility/v1";
const DEFAULT_OLLAMA_BASE: &str = "http://localhost:11434/v1";

/// Create a `dyn Provider` from per-request credentials, dispatching on
/// `provider_type`. The provider instance holds the API key only for the
/// duration of the task.
pub fn create_provider_from_spec(guard: &CredentialGuard) -> anyhow::Result<Box<dyn Provider>> {
    let api_key = guard.api_key().to_string();
    let model = guard.model().to_string();
    let explicit_base = guard.base_url().map(String::from);

    match guard.provider_type() {
        "anthropic" => Ok(Box::new(AnthropicProvider::new(api_key, model, explicit_base))),
        "gemini" => Ok(Box::new(GeminiProvider::new(api_key, model, explicit_base))),
        "mistral" => Ok(Box::new(OpenAiCompatibleProvider::new(
            api_key,
            model,
            Some(explicit_base.unwrap_or_else(|| DEFAULT_MISTRAL_BASE.to_string())),
        ))),
        "deepseek" => Ok(Box::new(OpenAiCompatibleProvider::new(
            api_key,
            model,
            Some(explicit_base.unwrap_or_else(|| DEFAULT_DEEPSEEK_BASE.to_string())),
        ))),
        "groq" => Ok(Box::new(OpenAiCompatibleProvider::new(
            api_key,
            model,
            Some(explicit_base.unwrap_or_else(|| DEFAULT_GROQ_BASE.to_string())),
        ))),
        "cohere" => Ok(Box::new(OpenAiCompatibleProvider::new(
            api_key,
            model,
            Some(explicit_base.unwrap_or_else(|| DEFAULT_COHERE_BASE.to_string())),
        ))),
        "ollama" => Ok(Box::new(OpenAiCompatibleProvider::new(
            api_key,
            model,
            Some(explicit_base.unwrap_or_else(|| DEFAULT_OLLAMA_BASE.to_string())),
        ))),
        _ => Ok(Box::new(OpenAiCompatibleProvider::new(
            api_key,
            model,
            Some(explicit_base.unwrap_or_else(|| DEFAULT_OPENAI_BASE.to_string())),
        ))),
    }
}
