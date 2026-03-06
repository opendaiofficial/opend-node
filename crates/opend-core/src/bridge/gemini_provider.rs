use std::time::Duration;

use async_trait::async_trait;
use opend_engine::providers::{
    ChatRequest, ChatResponse, NormalizedStopReason, Provider, ProviderCapabilities,
    TokenUsage, ToolCall,
};
use zeroize::Zeroizing;

const GEMINI_TIMEOUT_SECS: u64 = 120;
const GEMINI_CONNECT_TIMEOUT_SECS: u64 = 10;

pub struct GeminiProvider {
    client: reqwest::Client,
    api_key: Zeroizing<String>,
    base_url: String,
}

impl GeminiProvider {
    pub fn new(api_key: String, _model: String, base_url: Option<String>) -> Self {
        let base_url = base_url
            .unwrap_or_else(|| "https://generativelanguage.googleapis.com/v1beta".to_string());
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(GEMINI_TIMEOUT_SECS))
            .connect_timeout(Duration::from_secs(GEMINI_CONNECT_TIMEOUT_SECS))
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

fn stop_reason_from_gemini(raw: &str) -> NormalizedStopReason {
    match raw {
        "STOP" => NormalizedStopReason::EndTurn,
        "MAX_TOKENS" => NormalizedStopReason::MaxTokens,
        "SAFETY" | "RECITATION" | "BLOCKLIST" => NormalizedStopReason::SafetyBlocked,
        _ => NormalizedStopReason::Unknown(raw.to_string()),
    }
}

#[async_trait]
impl Provider for GeminiProvider {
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
            "contents": [{"role": "user", "parts": [{"text": message}]}],
            "generationConfig": {"temperature": temperature},
        });
        if let Some(sys) = system_prompt {
            body["systemInstruction"] = serde_json::json!({"parts": [{"text": sys}]});
        }

        let url = format!(
            "{}/models/{}:generateContent?key={}",
            self.base_url,
            model,
            self.api_key.as_str()
        );

        let resp = self
            .client
            .post(&url)
            .header("content-type", "application/json")
            .json(&body)
            .send()
            .await?;

        let status = resp.status();
        let json: serde_json::Value = resp.json().await?;

        if !status.is_success() {
            let msg = json["error"]["message"]
                .as_str()
                .unwrap_or("Unknown Gemini API error");
            anyhow::bail!("LLM API error ({}): {}", status, msg);
        }

        let text = json["candidates"][0]["content"]["parts"][0]["text"]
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
        let mut contents = Vec::new();
        let mut system_text = None;

        for msg in request.messages {
            match msg.role.as_str() {
                "system" => {
                    system_text = Some(msg.content.clone());
                }
                "assistant" => {
                    contents.push(serde_json::json!({
                        "role": "model",
                        "parts": [{"text": &msg.content}]
                    }));
                }
                "tool" => {
                    contents.push(serde_json::json!({
                        "role": "function",
                        "parts": [{"functionResponse": {
                            "name": "tool_result",
                            "response": {"result": &msg.content}
                        }}]
                    }));
                }
                _ => {
                    contents.push(serde_json::json!({
                        "role": "user",
                        "parts": [{"text": &msg.content}]
                    }));
                }
            }
        }

        let mut body = serde_json::json!({
            "contents": contents,
            "generationConfig": {"temperature": temperature},
        });

        if let Some(sys) = &system_text {
            body["systemInstruction"] = serde_json::json!({"parts": [{"text": sys}]});
        }

        if let Some(tool_specs) = request.tools {
            if !tool_specs.is_empty() {
                let declarations: Vec<serde_json::Value> = tool_specs
                    .iter()
                    .map(|t| {
                        serde_json::json!({
                            "name": t.name,
                            "description": t.description,
                            "parameters": t.parameters,
                        })
                    })
                    .collect();
                body["tools"] =
                    serde_json::json!([{"functionDeclarations": declarations}]);
            }
        }

        let url = format!(
            "{}/models/{}:generateContent?key={}",
            self.base_url,
            model,
            self.api_key.as_str()
        );

        let resp = self
            .client
            .post(&url)
            .header("content-type", "application/json")
            .json(&body)
            .send()
            .await?;

        let status = resp.status();
        let json: serde_json::Value = resp.json().await?;

        if !status.is_success() {
            let msg = json["error"]["message"]
                .as_str()
                .unwrap_or("Unknown Gemini API error");
            anyhow::bail!("LLM API error ({}): {}", status, msg);
        }

        let candidate = &json["candidates"][0];
        let parts = candidate["content"]["parts"].as_array();

        let mut text_parts = Vec::new();
        let mut tool_calls = Vec::new();

        if let Some(parts) = parts {
            for part in parts {
                if let Some(t) = part["text"].as_str() {
                    text_parts.push(t.to_string());
                }
                if let Some(fc) = part.get("functionCall") {
                    let name = fc["name"].as_str().unwrap_or("").to_string();
                    let arguments =
                        serde_json::to_string(&fc["args"]).unwrap_or_else(|_| "{}".into());
                    tool_calls.push(ToolCall {
                        id: format!("call_{}", uuid::Uuid::new_v4()),
                        name,
                        arguments,
                    });
                }
            }
        }

        let usage = json["usageMetadata"].as_object().map(|u| TokenUsage {
            input_tokens: u.get("promptTokenCount").and_then(|v| v.as_u64()),
            output_tokens: u.get("candidatesTokenCount").and_then(|v| v.as_u64()),
        });

        let raw_stop = candidate["finishReason"].as_str().map(String::from);
        let stop_reason = raw_stop
            .as_deref()
            .map(stop_reason_from_gemini);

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
