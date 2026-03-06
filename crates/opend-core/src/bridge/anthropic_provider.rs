use std::time::Duration;

use async_trait::async_trait;
use opend_engine::providers::{
    ChatRequest, ChatResponse, NormalizedStopReason, Provider, ProviderCapabilities,
    TokenUsage, ToolCall,
};
use zeroize::Zeroizing;

const ANTHROPIC_TIMEOUT_SECS: u64 = 120;
const ANTHROPIC_CONNECT_TIMEOUT_SECS: u64 = 10;
const ANTHROPIC_API_VERSION: &str = "2023-06-01";

pub struct AnthropicProvider {
    client: reqwest::Client,
    api_key: Zeroizing<String>,
    base_url: String,
}

impl AnthropicProvider {
    pub fn new(api_key: String, _model: String, base_url: Option<String>) -> Self {
        let base_url = base_url.unwrap_or_else(|| "https://api.anthropic.com".to_string());
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(ANTHROPIC_TIMEOUT_SECS))
            .connect_timeout(Duration::from_secs(ANTHROPIC_CONNECT_TIMEOUT_SECS))
            .pool_max_idle_per_host(10)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            client,
            api_key: Zeroizing::new(api_key),
            base_url,
        }
    }
}

fn stop_reason_from_anthropic(raw: &str) -> NormalizedStopReason {
    match raw {
        "end_turn" => NormalizedStopReason::EndTurn,
        "tool_use" => NormalizedStopReason::ToolCall,
        "max_tokens" => NormalizedStopReason::MaxTokens,
        _ => NormalizedStopReason::Unknown(raw.to_string()),
    }
}

#[async_trait]
impl Provider for AnthropicProvider {
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            native_tool_calling: true,
            vision: true,
        }
    }

    async fn chat_with_system(
        &self,
        system_prompt: Option<&str>,
        message: &str,
        model: &str,
        temperature: f64,
    ) -> anyhow::Result<String> {
        let mut body = serde_json::json!({
            "model": model,
            "max_tokens": 4096,
            "messages": [{"role": "user", "content": message}],
            "temperature": temperature,
        });
        if let Some(sys) = system_prompt {
            body["system"] = serde_json::Value::String(sys.to_string());
        }

        let resp = self
            .client
            .post(format!("{}/v1/messages", self.base_url))
            .header("x-api-key", self.api_key.as_str())
            .header("anthropic-version", ANTHROPIC_API_VERSION)
            .header("content-type", "application/json")
            .json(&body)
            .send()
            .await?;

        let status = resp.status();
        let json: serde_json::Value = resp.json().await?;

        if !status.is_success() {
            let msg = json["error"]["message"]
                .as_str()
                .unwrap_or("Unknown Anthropic API error");
            anyhow::bail!("LLM API error ({}): {}", status, msg);
        }

        let text = extract_text_from_content(&json["content"]);
        Ok(text)
    }

    async fn chat(
        &self,
        request: ChatRequest<'_>,
        model: &str,
        temperature: f64,
    ) -> anyhow::Result<ChatResponse> {
        let mut system_text = None;
        let mut messages = Vec::new();

        for msg in request.messages {
            match msg.role.as_str() {
                "system" => {
                    system_text = Some(msg.content.clone());
                }
                "assistant" => {
                    messages.push(serde_json::json!({
                        "role": "assistant",
                        "content": [{"type": "text", "text": &msg.content}]
                    }));
                }
                "tool" => {
                    if let Some(last) = messages.last_mut() {
                        if last["role"] == "user" {
                            if let Some(arr) = last["content"].as_array_mut() {
                                arr.push(serde_json::json!({
                                    "type": "tool_result",
                                    "tool_use_id": "pending",
                                    "content": &msg.content
                                }));
                                continue;
                            }
                        }
                    }
                    messages.push(serde_json::json!({
                        "role": "user",
                        "content": [{"type": "tool_result", "tool_use_id": "pending", "content": &msg.content}]
                    }));
                }
                _ => {
                    messages.push(serde_json::json!({
                        "role": "user",
                        "content": &msg.content
                    }));
                }
            }
        }

        let mut body = serde_json::json!({
            "model": model,
            "max_tokens": 4096,
            "messages": messages,
            "temperature": temperature,
        });

        if let Some(sys) = &system_text {
            body["system"] = serde_json::Value::String(sys.clone());
        }

        if let Some(tool_specs) = request.tools {
            if !tool_specs.is_empty() {
                let tools: Vec<serde_json::Value> = tool_specs
                    .iter()
                    .map(|t| {
                        serde_json::json!({
                            "name": t.name,
                            "description": t.description,
                            "input_schema": t.parameters,
                        })
                    })
                    .collect();
                body["tools"] = serde_json::Value::Array(tools);
            }
        }

        let resp = self
            .client
            .post(format!("{}/v1/messages", self.base_url))
            .header("x-api-key", self.api_key.as_str())
            .header("anthropic-version", ANTHROPIC_API_VERSION)
            .header("content-type", "application/json")
            .json(&body)
            .send()
            .await?;

        let status = resp.status();
        let json: serde_json::Value = resp.json().await?;

        if !status.is_success() {
            let msg = json["error"]["message"]
                .as_str()
                .unwrap_or("Unknown Anthropic API error");
            anyhow::bail!("LLM API error ({}): {}", status, msg);
        }

        let content = json["content"].as_array();
        let mut text_parts = Vec::new();
        let mut tool_calls = Vec::new();

        if let Some(blocks) = content {
            for block in blocks {
                match block["type"].as_str() {
                    Some("text") => {
                        if let Some(t) = block["text"].as_str() {
                            text_parts.push(t.to_string());
                        }
                    }
                    Some("tool_use") => {
                        let id = block["id"].as_str().unwrap_or("").to_string();
                        let name = block["name"].as_str().unwrap_or("").to_string();
                        let arguments =
                            serde_json::to_string(&block["input"]).unwrap_or_else(|_| "{}".into());
                        tool_calls.push(ToolCall {
                            id,
                            name,
                            arguments,
                        });
                    }
                    _ => {}
                }
            }
        }

        let usage = json["usage"].as_object().map(|u| TokenUsage {
            input_tokens: u.get("input_tokens").and_then(|v| v.as_u64()),
            output_tokens: u.get("output_tokens").and_then(|v| v.as_u64()),
        });

        let raw_stop = json["stop_reason"].as_str().map(String::from);
        let stop_reason = raw_stop
            .as_deref()
            .map(stop_reason_from_anthropic);

        let text = if text_parts.is_empty() {
            None
        } else {
            Some(text_parts.join(""))
        };

        Ok(ChatResponse {
            text,
            tool_calls,
            usage,
            reasoning_content: None,
            stop_reason,
            raw_stop_reason: raw_stop,
        })
    }
}

fn extract_text_from_content(content: &serde_json::Value) -> String {
    if let Some(blocks) = content.as_array() {
        blocks
            .iter()
            .filter_map(|b| {
                if b["type"].as_str() == Some("text") {
                    b["text"].as_str().map(String::from)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join("")
    } else {
        String::new()
    }
}
