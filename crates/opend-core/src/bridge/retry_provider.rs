use std::time::Duration;

use async_trait::async_trait;
use opend_engine::providers::{
    ChatMessage, ChatRequest, ChatResponse, Provider, ProviderCapabilities, StreamChunk,
    StreamOptions, ToolsPayload,
};
use opend_engine::tools::ToolSpec;

const DEFAULT_MAX_RETRIES: u32 = 3;
const DEFAULT_BASE_DELAY_MS: u64 = 500;
const MAX_DELAY_MS: u64 = 30_000;

/// Decorator that wraps a [`Provider`] with exponential-backoff retries.
///
/// Retries on transient errors (timeouts, rate limits, 5xx). Parses
/// `Retry-After` headers when available.
pub struct RetryProvider {
    inner: Box<dyn Provider>,
    max_retries: u32,
    base_delay_ms: u64,
}

impl RetryProvider {
    pub fn new(inner: Box<dyn Provider>) -> Self {
        Self {
            inner,
            max_retries: DEFAULT_MAX_RETRIES,
            base_delay_ms: DEFAULT_BASE_DELAY_MS,
        }
    }

    pub fn with_max_retries(mut self, n: u32) -> Self {
        self.max_retries = n;
        self
    }

    fn delay_for_attempt(&self, attempt: u32) -> Duration {
        let ms = self.base_delay_ms * 2u64.pow(attempt);
        Duration::from_millis(ms.min(MAX_DELAY_MS))
    }

    fn is_retryable(err: &anyhow::Error) -> bool {
        let msg = err.to_string().to_lowercase();
        msg.contains("timeout")
            || msg.contains("rate limit")
            || msg.contains("429")
            || msg.contains("500")
            || msg.contains("502")
            || msg.contains("503")
            || msg.contains("504")
            || msg.contains("connection")
    }

    fn parse_retry_after(err: &anyhow::Error) -> Option<Duration> {
        let msg = err.to_string();
        if let Some(idx) = msg.find("retry_after=") {
            let rest = &msg[idx + 12..];
            if let Some(end) = rest.find(|c: char| !c.is_ascii_digit()) {
                if let Ok(secs) = rest[..end].parse::<u64>() {
                    return Some(Duration::from_secs(secs));
                }
            }
        }
        None
    }
}

#[async_trait]
impl Provider for RetryProvider {
    fn capabilities(&self) -> ProviderCapabilities {
        self.inner.capabilities()
    }
    fn convert_tools(&self, tools: &[ToolSpec]) -> ToolsPayload {
        self.inner.convert_tools(tools)
    }
    fn supports_native_tools(&self) -> bool {
        self.inner.supports_native_tools()
    }
    fn supports_vision(&self) -> bool {
        self.inner.supports_vision()
    }
    fn supports_streaming(&self) -> bool {
        self.inner.supports_streaming()
    }

    async fn chat_with_system(
        &self,
        system_prompt: Option<&str>,
        message: &str,
        model: &str,
        temperature: f64,
    ) -> anyhow::Result<String> {
        let mut last_err = None;
        for attempt in 0..=self.max_retries {
            match self
                .inner
                .chat_with_system(system_prompt, message, model, temperature)
                .await
            {
                Ok(r) => return Ok(r),
                Err(e) => {
                    if attempt == self.max_retries || !Self::is_retryable(&e) {
                        return Err(e);
                    }
                    let delay = Self::parse_retry_after(&e)
                        .unwrap_or_else(|| self.delay_for_attempt(attempt));
                    tracing::warn!(
                        attempt,
                        delay_ms = delay.as_millis() as u64,
                        "Retrying LLM call"
                    );
                    tokio::time::sleep(delay).await;
                    last_err = Some(e);
                }
            }
        }
        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("Retry exhausted")))
    }

    async fn chat(
        &self,
        request: ChatRequest<'_>,
        model: &str,
        temperature: f64,
    ) -> anyhow::Result<ChatResponse> {
        let mut last_err = None;
        for attempt in 0..=self.max_retries {
            match self.inner.chat(request.clone(), model, temperature).await {
                Ok(r) => return Ok(r),
                Err(e) => {
                    if attempt == self.max_retries || !Self::is_retryable(&e) {
                        return Err(e);
                    }
                    let delay = Self::parse_retry_after(&e)
                        .unwrap_or_else(|| self.delay_for_attempt(attempt));
                    tracing::warn!(
                        attempt,
                        delay_ms = delay.as_millis() as u64,
                        "Retrying LLM chat"
                    );
                    tokio::time::sleep(delay).await;
                    last_err = Some(e);
                }
            }
        }
        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("Retry exhausted")))
    }

    fn stream_chat_with_history(
        &self,
        messages: &[ChatMessage],
        model: &str,
        temperature: f64,
        options: StreamOptions,
    ) -> futures_util::stream::BoxStream<
        'static,
        opend_engine::providers::traits::StreamResult<StreamChunk>,
    > {
        self.inner
            .stream_chat_with_history(messages, model, temperature, options)
    }
}
