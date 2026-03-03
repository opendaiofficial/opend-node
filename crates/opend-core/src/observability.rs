use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;
use opend_engine::hooks::ExecutionHooks;
use opend_engine::observability::{Observer, ObserverEvent, ObserverMetric};
use opend_engine::providers::{ChatMessage, ChatResponse};
use opend_engine::tools::ToolResult;

/// ExecutionHooks implementation that forwards events to an Observer.
pub struct ObservingHooks {
    observer: Arc<dyn Observer>,
    provider: String,
    model: String,
    llm_call_start: parking_lot::Mutex<Option<Instant>>,
}

impl ObservingHooks {
    pub fn new(observer: Arc<dyn Observer>, provider: String, model: String) -> Self {
        Self {
            observer,
            provider,
            model,
            llm_call_start: parking_lot::Mutex::new(None),
        }
    }
}

#[async_trait]
impl ExecutionHooks for ObservingHooks {
    async fn pre_llm_call(&self, messages: &[ChatMessage]) -> anyhow::Result<()> {
        *self.llm_call_start.lock() = Some(Instant::now());
        self.observer.record_event(&ObserverEvent::LlmRequest {
            provider: self.provider.clone(),
            model: self.model.clone(),
            messages_count: messages.len(),
        });
        Ok(())
    }

    async fn post_llm_call(&self, response: &ChatResponse) -> anyhow::Result<()> {
        let duration = self
            .llm_call_start
            .lock()
            .take()
            .map(|s| s.elapsed())
            .unwrap_or_default();

        let (input_tokens, output_tokens) = response
            .usage
            .as_ref()
            .map(|u| (u.input_tokens, u.output_tokens))
            .unwrap_or((None, None));

        self.observer.record_event(&ObserverEvent::LlmResponse {
            provider: self.provider.clone(),
            model: self.model.clone(),
            duration,
            success: true,
            error_message: None,
            input_tokens,
            output_tokens,
        });

        self.observer
            .record_metric(&ObserverMetric::RequestLatency(duration));
        if let Some(tokens) = input_tokens.zip(output_tokens).map(|(i, o)| i + o) {
            self.observer
                .record_metric(&ObserverMetric::TokensUsed(tokens));
        }
        Ok(())
    }

    async fn pre_tool_call(&self, tool: &str, _args: &serde_json::Value) -> anyhow::Result<()> {
        self.observer.record_event(&ObserverEvent::ToolCallStart {
            tool: tool.to_string(),
        });
        Ok(())
    }

    async fn post_tool_call(&self, tool: &str, result: &ToolResult) -> anyhow::Result<()> {
        self.observer.record_event(&ObserverEvent::ToolCall {
            tool: tool.to_string(),
            duration: std::time::Duration::ZERO,
            success: result.success,
        });
        Ok(())
    }

    async fn on_iteration_end(&self, _iteration: u32) -> anyhow::Result<()> {
        self.observer.record_event(&ObserverEvent::TurnComplete);
        Ok(())
    }
}

/// Observer that records metrics via the `metrics` crate (Prometheus-compatible).
pub struct PrometheusObserver;

impl Observer for PrometheusObserver {
    fn record_event(&self, event: &ObserverEvent) {
        match event {
            ObserverEvent::LlmRequest {
                provider, model, ..
            } => {
                metrics::counter!("opend_llm_requests_total", "provider" => provider.clone(), "model" => model.clone()).increment(1);
            }
            ObserverEvent::LlmResponse {
                provider,
                model,
                duration,
                success,
                input_tokens,
                output_tokens,
                ..
            } => {
                metrics::histogram!("opend_llm_latency_ms", "provider" => provider.clone(), "model" => model.clone())
                    .record(duration.as_millis() as f64);
                if !success {
                    metrics::counter!("opend_llm_errors_total", "provider" => provider.clone(), "model" => model.clone()).increment(1);
                }
                if let Some(input) = input_tokens {
                    metrics::counter!("opend_llm_input_tokens_total", "provider" => provider.clone(), "model" => model.clone()).increment(*input);
                }
                if let Some(output) = output_tokens {
                    metrics::counter!("opend_llm_output_tokens_total", "provider" => provider.clone(), "model" => model.clone()).increment(*output);
                }
            }
            ObserverEvent::ToolCall {
                tool,
                duration,
                success,
            } => {
                metrics::counter!("opend_tool_calls_total", "tool" => tool.clone(), "success" => success.to_string()).increment(1);
                metrics::histogram!("opend_tool_latency_ms", "tool" => tool.clone())
                    .record(duration.as_millis() as f64);
            }
            _ => {}
        }
    }

    fn record_metric(&self, metric: &ObserverMetric) {
        match metric {
            ObserverMetric::RequestLatency(d) => {
                metrics::histogram!("opend_request_latency_ms").record(d.as_millis() as f64);
            }
            ObserverMetric::TokensUsed(t) => {
                metrics::counter!("opend_tokens_total").increment(*t);
            }
            ObserverMetric::ActiveSessions(s) => {
                metrics::gauge!("opend_active_sessions").set(*s as f64);
            }
            ObserverMetric::QueueDepth(d) => {
                metrics::gauge!("opend_queue_depth").set(*d as f64);
            }
        }
    }

    fn name(&self) -> &str {
        "prometheus"
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
