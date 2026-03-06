use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use opend_engine::tools::{Tool, ToolResult};
use tokio::sync::Semaphore;

use crate::config::BrowserConfig;

/// Remote browser tool that connects to a browser service (Steel.dev, Browserless,
/// or any CDP-compatible endpoint) via WebSocket. The node never runs a browser
/// process locally — all execution happens on the remote service.
pub struct BrowserTool {
    config: BrowserConfig,
    client: reqwest::Client,
    session_semaphore: Arc<Semaphore>,
}

impl BrowserTool {
    pub fn new(config: BrowserConfig) -> Self {
        let permits = config.max_concurrent_sessions as usize;
        Self {
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(config.session_timeout_secs))
                .build()
                .unwrap_or_default(),
            session_semaphore: Arc::new(Semaphore::new(permits)),
            config,
        }
    }
}

#[async_trait]
impl Tool for BrowserTool {
    fn name(&self) -> &str {
        "opend_browser"
    }

    fn description(&self) -> &str {
        "Navigate web pages, click elements, extract content via a remote browser service. \
         Actions: navigate, click, type, extract, screenshot, evaluate."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["navigate", "click", "type", "extract", "screenshot", "evaluate"],
                    "description": "Browser action to perform"
                },
                "url": { "type": "string", "description": "URL to navigate to (for 'navigate')" },
                "selector": { "type": "string", "description": "CSS selector (for click/type/extract)" },
                "text": { "type": "string", "description": "Text to type (for 'type')" },
                "script": { "type": "string", "description": "JavaScript to evaluate (for 'evaluate')" }
            },
            "required": ["action"]
        })
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let service_url = match &self.config.service_url {
            Some(u) => u.clone(),
            None => {
                return Ok(ToolResult {
                    success: false,
                    output: String::new(),
                    error: Some("Browser service URL not configured".into()),
                })
            }
        };

        let _permit = self
            .session_semaphore
            .acquire()
            .await
            .map_err(|_| anyhow::anyhow!("Browser session semaphore closed"))?;

        let action = args["action"].as_str().unwrap_or("");

        let payload = serde_json::json!({
            "action": action,
            "url": args.get("url"),
            "selector": args.get("selector"),
            "text": args.get("text"),
            "script": args.get("script"),
        });

        let mut req = self.client.post(&service_url).json(&payload);
        if let Some(ref key) = self.config.api_key {
            req = req.bearer_auth(key);
        }

        match req.send().await {
            Ok(resp) => {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                if status.is_success() {
                    Ok(ToolResult {
                        success: true,
                        output: body,
                        error: None,
                    })
                } else {
                    Ok(ToolResult {
                        success: false,
                        output: body,
                        error: Some(format!("Browser service returned {status}")),
                    })
                }
            }
            Err(e) => Ok(ToolResult {
                success: false,
                output: String::new(),
                error: Some(format!("Browser service error: {e}")),
            }),
        }
    }
}
