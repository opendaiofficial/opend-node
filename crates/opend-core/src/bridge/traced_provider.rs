use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;
use opend_engine::providers::{
    ChatMessage, ChatRequest, ChatResponse, Provider, ProviderCapabilities, StreamChunk,
    StreamOptions, ToolsPayload,
};
use opend_engine::tools::ToolSpec;

use crate::proof::cost::CostAttestor;
use crate::proof::tracer::ExecutionTracer;
use crate::security::resource_limits::ResourceLimits;

pub struct TracedProvider {
    inner: Box<dyn Provider>,
    tracer: Arc<ExecutionTracer>,
    cost_attestor: Arc<CostAttestor>,
    resource_limits: Arc<ResourceLimits>,
    model: String,
}

impl TracedProvider {
    pub fn new(
        inner: Box<dyn Provider>,
        tracer: Arc<ExecutionTracer>,
        cost_attestor: Arc<CostAttestor>,
        resource_limits: Arc<ResourceLimits>,
        model: String,
    ) -> Self {
        Self {
            inner,
            tracer,
            cost_attestor,
            resource_limits,
            model,
        }
    }
}

#[async_trait]
impl Provider for TracedProvider {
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
        self.inner
            .chat_with_system(system_prompt, message, model, temperature)
            .await
    }

    async fn chat(
        &self,
        request: ChatRequest<'_>,
        model: &str,
        temperature: f64,
    ) -> anyhow::Result<ChatResponse> {
        if let Err(e) = self.resource_limits.check_llm_budget() {
            anyhow::bail!(e);
        }

        let start = Instant::now();
        let result = self.inner.chat(request, model, temperature).await?;
        let duration_ms = start.elapsed().as_millis() as u64;

        let (input_tokens, output_tokens) = result
            .usage
            .as_ref()
            .map(|u| (u.input_tokens.unwrap_or(0), u.output_tokens.unwrap_or(0)))
            .unwrap_or((0, 0));

        self.tracer.record_llm_call(
            &self.model,
            input_tokens,
            output_tokens,
            result.text_or_empty(),
            duration_ms,
        );
        self.cost_attestor
            .record_llm_call(&self.model, input_tokens, output_tokens);

        Ok(result)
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
