use async_trait::async_trait;
use opend_engine::tools::mcp_protocol::{JsonRpcRequest, JsonRpcResponse, McpToolsListResult};
use opend_engine::tools::mcp_tool::McpToolWrapper;
use opend_engine::tools::{Tool, ToolResult};

use crate::config::ToolConfig;

/// Resolves tool configs into live tool instances at request time.
pub struct ToolPool;

impl ToolPool {
    pub fn new() -> Self {
        Self
    }

    /// Resolve tool configs into live tool instances.
    /// MCP tools connect to the server and list available tools.
    /// HTTP tools make outbound HTTP requests.
    pub async fn resolve_tools(&self, _agent: &str, configs: &[ToolConfig]) -> Vec<Box<dyn Tool>> {
        let mut tools: Vec<Box<dyn Tool>> = Vec::new();

        for config in configs {
            match config {
                ToolConfig::Mcp { endpoint } => match resolve_mcp_tools(endpoint).await {
                    Ok(mcp_tools) => tools.extend(mcp_tools),
                    Err(e) => {
                        tracing::warn!(endpoint = %endpoint, error = %e, "Failed to connect to MCP server, skipping");
                    }
                },
                ToolConfig::Http { endpoint, name } => {
                    tools.push(Box::new(HttpTool {
                        name: name.clone(),
                        endpoint: endpoint.clone(),
                        client: reqwest::Client::new(),
                    }));
                }
                ToolConfig::Wasm { path } => {
                    tracing::warn!(path = %path.display(), "WASM tool runtime not yet bundled, skipping");
                }
            }
        }

        tools
    }
}

impl Default for ToolPool {
    fn default() -> Self {
        Self::new()
    }
}

/// Connect to an MCP server via HTTP, list tools, and wrap each as a `McpToolWrapper`.
async fn resolve_mcp_tools(endpoint: &str) -> anyhow::Result<Vec<Box<dyn Tool>>> {
    let client = reqwest::Client::new();

    let init_req = JsonRpcRequest::new(
        1,
        "initialize",
        serde_json::json!({
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": { "name": "opend-node", "version": env!("CARGO_PKG_VERSION") }
        }),
    );

    let init_resp: JsonRpcResponse = client
        .post(endpoint)
        .json(&init_req)
        .send()
        .await?
        .json()
        .await?;

    if let Some(err) = init_resp.error {
        anyhow::bail!("MCP initialize error: {}", err.message);
    }

    let list_req = JsonRpcRequest::new(2, "tools/list", serde_json::json!({}));
    let list_resp: JsonRpcResponse = client
        .post(endpoint)
        .json(&list_req)
        .send()
        .await?
        .json()
        .await?;

    let result_value = list_resp
        .result
        .ok_or_else(|| anyhow::anyhow!("MCP tools/list returned no result"))?;

    let list_result: McpToolsListResult = serde_json::from_value(result_value)?;

    let mut tools: Vec<Box<dyn Tool>> = Vec::new();
    for tool_def in list_result.tools {
        let tool_name = tool_def.name.clone();
        let ep = endpoint.to_string();
        let http = client.clone();

        let call_fn: Box<
            dyn Fn(
                    serde_json::Value,
                )
                    -> futures_util::future::BoxFuture<'static, anyhow::Result<String>>
                + Send
                + Sync,
        > = Box::new(move |args| {
            let name = tool_name.clone();
            let endpoint = ep.clone();
            let client = http.clone();
            Box::pin(async move { call_mcp_tool(&client, &endpoint, &name, args).await })
        });

        tools.push(Box::new(McpToolWrapper::new(
            tool_def.name.clone(),
            tool_def,
            call_fn,
        )));
    }

    Ok(tools)
}

async fn call_mcp_tool(
    client: &reqwest::Client,
    endpoint: &str,
    tool_name: &str,
    args: serde_json::Value,
) -> anyhow::Result<String> {
    let req = JsonRpcRequest::new(
        0,
        "tools/call",
        serde_json::json!({
            "name": tool_name,
            "arguments": args,
        }),
    );

    let resp: JsonRpcResponse = client
        .post(endpoint)
        .json(&req)
        .send()
        .await?
        .json()
        .await?;

    if let Some(err) = resp.error {
        anyhow::bail!("MCP tool call error: {}", err.message);
    }

    let result = resp.result.unwrap_or(serde_json::Value::Null);

    if let Some(content) = result.get("content").and_then(|c| c.as_array()) {
        let texts: Vec<&str> = content
            .iter()
            .filter_map(|item| item.get("text").and_then(|t| t.as_str()))
            .collect();
        Ok(texts.join("\n"))
    } else {
        Ok(serde_json::to_string(&result)?)
    }
}

struct HttpTool {
    name: String,
    endpoint: String,
    client: reqwest::Client,
}

#[async_trait]
impl Tool for HttpTool {
    fn name(&self) -> &str {
        &self.name
    }
    fn description(&self) -> &str {
        "Makes HTTP requests to a configured endpoint"
    }
    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "method": {
                    "type": "string",
                    "enum": ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD"],
                    "default": "GET",
                    "description": "HTTP method"
                },
                "path": {
                    "type": "string",
                    "default": "",
                    "description": "Path appended to the tool endpoint"
                },
                "headers": {
                    "type": "object",
                    "additionalProperties": { "type": "string" },
                    "description": "HTTP headers as key-value pairs"
                },
                "body": {
                    "type": "string",
                    "description": "Request body (for POST/PUT/PATCH)"
                }
            }
        })
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let method_str = args
            .get("method")
            .and_then(|v| v.as_str())
            .unwrap_or("GET");
        let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
        let url = if path.is_empty() {
            self.endpoint.clone()
        } else {
            format!("{}/{}", self.endpoint.trim_end_matches('/'), path.trim_start_matches('/'))
        };

        let method: reqwest::Method = method_str
            .parse()
            .map_err(|_| anyhow::anyhow!("Invalid HTTP method: {}", method_str))?;

        let mut request = self.client.request(method, &url);

        if let Some(headers) = args.get("headers").and_then(|v| v.as_object()) {
            for (k, v) in headers {
                if let Some(val) = v.as_str() {
                    request = request.header(k.as_str(), val);
                }
            }
        }

        if let Some(body) = args.get("body").and_then(|v| v.as_str()) {
            request = request.body(body.to_string());
        }

        let response = request.send().await.map_err(|e| anyhow::anyhow!("HTTP request failed: {}", e))?;
        let status = response.status().as_u16();
        let body = response
            .text()
            .await
            .unwrap_or_else(|e| format!("<failed to read response body: {}>", e));

        let output = serde_json::json!({
            "status": status,
            "body": body,
        });

        Ok(ToolResult {
            success: (200..300).contains(&(status as i32)),
            output: output.to_string(),
            error: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn resolve_http_produces_tool() {
        let pool = ToolPool::new();
        let configs = vec![ToolConfig::Http {
            endpoint: "http://api.example.com".into(),
            name: "my_api".into(),
        }];
        let tools = pool.resolve_tools("test-agent", &configs).await;
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name(), "my_api");
    }

    #[tokio::test]
    async fn wasm_tool_is_skipped() {
        let pool = ToolPool::new();
        let configs = vec![ToolConfig::Wasm {
            path: "/path/to/module.wasm".into(),
        }];
        let tools = pool.resolve_tools("agent", &configs).await;
        assert!(tools.is_empty());
    }
}
