use std::time::Duration;

use async_trait::async_trait;
use futures_util::{stream, StreamExt};
use opend_engine::providers::{
    ChatMessage, ChatRequest, ChatResponse, NormalizedStopReason, Provider, ProviderCapabilities,
    StreamChunk, StreamOptions, TokenUsage, ToolCall,
};
use opend_engine::providers::traits::{StreamError, StreamResult};
use zeroize::Zeroizing;

/// Generic OpenAI-compatible HTTP provider. Works with OpenAI, Ollama, vLLM,
/// LiteLLM, or any endpoint that speaks the `/v1/chat/completions` format.
pub struct OpenAiCompatibleProvider {
    client: reqwest::Client,
    api_key: Zeroizing<String>,
    base_url: String,
    model: String,
}

const LLM_TIMEOUT_SECS: u64 = 60;
const LLM_CONNECT_TIMEOUT_SECS: u64 = 10;

impl OpenAiCompatibleProvider {
    pub fn new(api_key: String, model: String, base_url: Option<String>) -> Self {
        let base_url = base_url.unwrap_or_else(|| "https://api.openai.com/v1".to_string());
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(LLM_TIMEOUT_SECS))
            .connect_timeout(Duration::from_secs(LLM_CONNECT_TIMEOUT_SECS))
            .pool_max_idle_per_host(10)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            client,
            api_key: Zeroizing::new(api_key),
            base_url,
            model,
        }
    }

    pub fn model(&self) -> &str {
        &self.model
    }
}

#[async_trait]
impl Provider for OpenAiCompatibleProvider {
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            native_tool_calling: true,
            vision: false,
        }
    }

    async fn chat_with_system(
        &self,
        system_prompt: Option<&str>,
        message: &str,
        model: &str,
        temperature: f64,
    ) -> anyhow::Result<String> {
        let mut messages = Vec::new();
        if let Some(sys) = system_prompt {
            messages.push(serde_json::json!({"role": "system", "content": sys}));
        }
        messages.push(serde_json::json!({"role": "user", "content": message}));

        let body = serde_json::json!({
            "model": model,
            "messages": messages,
            "temperature": temperature,
        });

        let resp = self
            .client
            .post(format!("{}/chat/completions", self.base_url))
            .bearer_auth(self.api_key.as_str())
            .json(&body)
            .send()
            .await?;

        let status = resp.status();
        let json: serde_json::Value = resp.json().await?;

        if !status.is_success() {
            let msg = json["error"]["message"]
                .as_str()
                .unwrap_or("Unknown API error");
            anyhow::bail!("LLM API error ({}): {}", status, msg);
        }

        let text = json["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or("")
            .to_string();
        Ok(text)
    }

    async fn chat(
        &self,
        request: ChatRequest<'_>,
        model: &str,
        temperature: f64,
    ) -> anyhow::Result<ChatResponse> {
        let messages: Vec<serde_json::Value> = request
            .messages
            .iter()
            .map(|m| serde_json::json!({"role": &m.role, "content": &m.content}))
            .collect();

        let mut body = serde_json::json!({
            "model": model,
            "messages": messages,
            "temperature": temperature,
        });

        if let Some(tool_specs) = request.tools {
            if !tool_specs.is_empty() {
                let tools: Vec<serde_json::Value> = tool_specs
                    .iter()
                    .map(|t| {
                        serde_json::json!({
                            "type": "function",
                            "function": {
                                "name": t.name,
                                "description": t.description,
                                "parameters": t.parameters,
                            }
                        })
                    })
                    .collect();
                body["tools"] = serde_json::Value::Array(tools);
            }
        }

        let resp = self
            .client
            .post(format!("{}/chat/completions", self.base_url))
            .bearer_auth(self.api_key.as_str())
            .json(&body)
            .send()
            .await?;

        let status = resp.status();
        let json: serde_json::Value = resp.json().await?;

        if !status.is_success() {
            let msg = json["error"]["message"]
                .as_str()
                .unwrap_or("Unknown API error");
            anyhow::bail!("LLM API error ({}): {}", status, msg);
        }

        let choice = &json["choices"][0];
        let message = &choice["message"];
        let text = message["content"].as_str().map(String::from);

        let usage_obj = &json["usage"];
        let usage = if usage_obj.is_object() {
            Some(TokenUsage {
                input_tokens: usage_obj["prompt_tokens"].as_u64(),
                output_tokens: usage_obj["completion_tokens"].as_u64(),
            })
        } else {
            None
        };

        let mut tool_calls = Vec::new();

        if let Some(tc_array) = message["tool_calls"].as_array() {
            for tc in tc_array {
                let id = tc["id"].as_str().unwrap_or("").to_string();
                let name = tc["function"]["name"].as_str().unwrap_or("").to_string();
                let arguments = tc["function"]["arguments"]
                    .as_str()
                    .unwrap_or("{}")
                    .to_string();
                tool_calls.push(ToolCall {
                    id,
                    name,
                    arguments,
                });
            }
        } else if let Some(fc) = message.get("function_call") {
            if fc.is_object() {
                let name = fc["name"].as_str().unwrap_or("").to_string();
                let arguments = fc["arguments"].as_str().unwrap_or("{}").to_string();
                tool_calls.push(ToolCall {
                    id: format!("call_{}", uuid::Uuid::new_v4()),
                    name,
                    arguments,
                });
            }
        }

        let raw_stop = choice["finish_reason"].as_str().map(String::from);
        let stop_reason = raw_stop
            .as_deref()
            .map(NormalizedStopReason::from_openai_finish_reason);

        Ok(ChatResponse {
            text,
            tool_calls,
            usage,
            reasoning_content: None,
            stop_reason,
            raw_stop_reason: raw_stop,
        })
    }

    fn supports_streaming(&self) -> bool {
        true
    }

    fn stream_chat_with_history(
        &self,
        messages: &[ChatMessage],
        model: &str,
        temperature: f64,
        _options: StreamOptions,
    ) -> stream::BoxStream<'static, StreamResult<StreamChunk>> {
        let msgs: Vec<serde_json::Value> = messages
            .iter()
            .map(|m| serde_json::json!({"role": &m.role, "content": &m.content}))
            .collect();
        let body = serde_json::json!({
            "model": model,
            "messages": msgs,
            "temperature": temperature,
            "stream": true,
        });
        let client = self.client.clone();
        let url = format!("{}/chat/completions", self.base_url);
        let api_key = self.api_key.clone();

        let fut = async move {
            let resp = client
                .post(&url)
                .bearer_auth(api_key.as_str())
                .json(&body)
                .send()
                .await
                .map_err(StreamError::Http)?;

            if !resp.status().is_success() {
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                return Err(StreamError::Provider(format!("HTTP {}: {}", status, text)));
            }

            Ok(resp)
        };

        let s = stream::once(fut).flat_map(|resp_result| match resp_result {
            Err(e) => stream::once(async move { Err(e) }).left_stream(),
            Ok(resp) => {
                stream::unfold(
                    (resp, String::new(), 0usize),
                    |(mut resp, mut buffer, mut token_count)| async move {
                        loop {
                            while let Some(line_end) = buffer.find('\n') {
                                let line = buffer[..line_end].trim().to_string();
                                buffer = buffer[line_end + 1..].to_string();

                                if line == "data: [DONE]" {
                                    return Some((
                                        Ok(StreamChunk {
                                            delta: String::new(),
                                            is_final: true,
                                            token_count,
                                        }),
                                        (resp, buffer, token_count),
                                    ));
                                }
                                if line.is_empty() {
                                    continue;
                                }
                                if let Some(json_str) = line.strip_prefix("data: ") {
                                    if let Ok(json) =
                                        serde_json::from_str::<serde_json::Value>(json_str)
                                    {
                                        if let Some(delta) =
                                            json["choices"][0]["delta"]["content"].as_str()
                                        {
                                            if !delta.is_empty() {
                                                token_count += 1;
                                                return Some((
                                                    Ok(StreamChunk {
                                                        delta: delta.to_string(),
                                                        is_final: false,
                                                        token_count,
                                                    }),
                                                    (resp, buffer, token_count),
                                                ));
                                            }
                                        }
                                    }
                                }
                            }

                            match resp.chunk().await {
                                Ok(Some(bytes)) => {
                                    buffer.push_str(&String::from_utf8_lossy(&bytes));
                                }
                                Ok(None) => {
                                    return Some((
                                        Ok(StreamChunk {
                                            delta: String::new(),
                                            is_final: true,
                                            token_count,
                                        }),
                                        (resp, buffer, token_count),
                                    ));
                                }
                                Err(e) => {
                                    return Some((
                                        Err(StreamError::Http(e)),
                                        (resp, buffer, token_count),
                                    ));
                                }
                            }
                        }
                    },
                )
                .right_stream()
            }
        });

        Box::pin(s)
    }
}
