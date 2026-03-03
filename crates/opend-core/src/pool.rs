use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use opend_engine::tools::mcp_protocol::{JsonRpcRequest, JsonRpcResponse, McpToolsListResult};
use opend_engine::tools::mcp_tool::McpToolWrapper;
use opend_engine::tools::{Tool, ToolResult};
use parking_lot::Mutex;

use crate::config::ToolConfig;

/// Manages reusable tool connections and cached modules.
pub struct ToolPool {
    cache: Mutex<HashMap<String, Vec<Arc<dyn Tool>>>>,
}

impl ToolPool {
    pub fn new() -> Self {
        Self {
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// Register a tool instance for reuse by agent name.
    pub fn register(&self, agent: &str, tool: Arc<dyn Tool>) {
        self.cache
            .lock()
            .entry(agent.to_string())
            .or_default()
            .push(tool);
    }

    /// Get all cached tools for an agent.
    pub fn get_tools(&self, agent: &str) -> Vec<Arc<dyn Tool>> {
        self.cache.lock().get(agent).cloned().unwrap_or_default()
    }

    /// Resolve tool configs into live tool instances.
    /// MCP tools connect to the server and list available tools.
    /// HTTP and WASM tools remain stubs until those subsystems are ready.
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
                ToolConfig::Http { endpoint: _, name } => {
                    tools.push(Box::new(StubTool {
                        name: name.clone(),
                        tool_type: "http".into(),
                    }));
                }
                ToolConfig::Wasm { path } => {
                    tools.push(Box::new(StubTool {
                        name: format!("wasm:{}", path.display()),
                        tool_type: "wasm".into(),
                    }));
                }
            }
        }

        tools
    }

    pub fn cached_agent_count(&self) -> usize {
        self.cache.lock().len()
    }

    pub fn clear(&self) {
        self.cache.lock().clear();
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

struct StubTool {
    name: String,
    tool_type: String,
}

#[async_trait]
impl Tool for StubTool {
    fn name(&self) -> &str {
        &self.name
    }
    fn description(&self) -> &str {
        "Stub tool - transport not yet implemented"
    }
    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({})
    }

    async fn execute(&self, _args: serde_json::Value) -> anyhow::Result<ToolResult> {
        anyhow::bail!(
            "Stub tool '{}' (type: {}) not connected -- use MCP transport instead",
            self.name,
            self.tool_type
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeTool(String);

    #[async_trait]
    impl Tool for FakeTool {
        fn name(&self) -> &str {
            &self.0
        }
        fn description(&self) -> &str {
            "fake"
        }
        fn parameters_schema(&self) -> serde_json::Value {
            serde_json::json!({})
        }
        async fn execute(&self, _args: serde_json::Value) -> anyhow::Result<ToolResult> {
            Ok(ToolResult {
                success: true,
                output: "ok".into(),
                error: None,
            })
        }
    }

    #[test]
    fn register_and_get_tools() {
        let pool = ToolPool::new();
        pool.register("agent-a", Arc::new(FakeTool("t1".into())));
        pool.register("agent-a", Arc::new(FakeTool("t2".into())));
        pool.register("agent-b", Arc::new(FakeTool("t3".into())));

        let tools_a = pool.get_tools("agent-a");
        assert_eq!(tools_a.len(), 2);
        assert_eq!(tools_a[0].name(), "t1");

        let tools_b = pool.get_tools("agent-b");
        assert_eq!(tools_b.len(), 1);
    }

    #[test]
    fn get_tools_empty() {
        let pool = ToolPool::new();
        assert!(pool.get_tools("nonexistent").is_empty());
    }

    #[tokio::test]
    async fn resolve_non_mcp_produces_stubs() {
        let pool = ToolPool::new();
        let configs = vec![
            ToolConfig::Http {
                endpoint: "http://api.example.com".into(),
                name: "my_api".into(),
            },
            ToolConfig::Wasm {
                path: "/path/to/module.wasm".into(),
            },
        ];
        let tools = pool.resolve_tools("test-agent", &configs).await;
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0].name(), "my_api");
        assert!(tools[1].name().starts_with("wasm:"));
    }

    #[test]
    fn clear_cache() {
        let pool = ToolPool::new();
        pool.register("a", Arc::new(FakeTool("t1".into())));
        assert_eq!(pool.cached_agent_count(), 1);
        pool.clear();
        assert_eq!(pool.cached_agent_count(), 0);
    }

    #[tokio::test]
    async fn stub_tool_fails_on_execute() {
        let pool = ToolPool::new();
        let configs = vec![ToolConfig::Http {
            endpoint: "test".into(),
            name: "test_http".into(),
        }];
        let tools = pool.resolve_tools("agent", &configs).await;
        let result = tools[0].execute(serde_json::json!({})).await;
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("not connected"));
    }
}
