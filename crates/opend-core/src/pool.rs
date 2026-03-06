use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use dashmap::DashMap;
use opend_engine::tools::mcp_protocol::{JsonRpcRequest, JsonRpcResponse, McpToolsListResult};
use opend_engine::tools::mcp_tool::McpToolWrapper;
use opend_engine::tools::{Tool, ToolResult};

use crate::bridge::WasmTool;
use crate::config::{ToolAuth, ToolConfig};

const MCP_CACHE_TTL_SECS: u64 = 300;

struct CachedMcpSpecs {
    specs: McpToolsListResult,
    fetched_at: Instant,
}

/// Resolves tool configs into live tool instances at request time.
/// MCP tools connect to the server and list available tools (with caching).
/// HTTP tools make outbound HTTP requests.
/// WASM tools load sandboxed plugins via Extism.
/// Built-in tools provide node-native utilities.
pub struct ToolPool {
    mcp_cache: Arc<DashMap<String, CachedMcpSpecs>>,
}

impl ToolPool {
    pub fn new() -> Self {
        Self {
            mcp_cache: Arc::new(DashMap::new()),
        }
    }

    pub async fn resolve_tools(&self, _agent: &str, configs: &[ToolConfig]) -> Vec<Box<dyn Tool>> {
        let mut tools: Vec<Box<dyn Tool>> = Vec::new();

        for config in configs {
            match config {
                ToolConfig::Mcp { endpoint, auth } => {
                    match resolve_mcp_tools(endpoint, auth.as_ref(), &self.mcp_cache).await {
                        Ok(mcp_tools) => tools.extend(mcp_tools),
                        Err(e) => {
                            tracing::warn!(endpoint = %endpoint, error = %e, "Failed to connect to MCP server, skipping");
                        }
                    }
                }
                ToolConfig::Http { endpoint, name } => {
                    tools.push(Box::new(HttpTool {
                        name: name.clone(),
                        endpoint: endpoint.clone(),
                        client: reqwest::Client::new(),
                    }));
                }
                ToolConfig::Wasm {
                    path,
                    allowed_hosts,
                    allowed_paths,
                    max_memory_mb,
                } => {
                    match WasmTool::load(path.as_path(), allowed_hosts, allowed_paths, *max_memory_mb)
                    {
                        Ok(wasm_tool) => tools.push(Box::new(wasm_tool)),
                        Err(e) => {
                            tracing::warn!(path = %path.display(), error = %e, "Failed to load WASM tool, skipping");
                        }
                    }
                }
                ToolConfig::BuiltIn { name } => {
                    if let Some(builtin) = resolve_builtin_tool(name) {
                        tools.push(builtin);
                    } else {
                        tracing::warn!(name = %name, "Unknown built-in tool, skipping");
                    }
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

fn apply_auth(
    builder: reqwest::RequestBuilder,
    auth: Option<&ToolAuth>,
) -> reqwest::RequestBuilder {
    match auth {
        Some(ToolAuth::Bearer { token }) => builder.bearer_auth(token),
        Some(ToolAuth::Header { name, value }) => builder.header(name.as_str(), value.as_str()),
        Some(ToolAuth::Basic { username, password }) => builder.basic_auth(username, Some(password)),
        None => builder,
    }
}

async fn resolve_mcp_tools(
    endpoint: &str,
    auth: Option<&ToolAuth>,
    cache: &DashMap<String, CachedMcpSpecs>,
) -> anyhow::Result<Vec<Box<dyn Tool>>> {
    let client = reqwest::Client::new();

    let list_result = if let Some(cached) = cache.get(endpoint) {
        if cached.fetched_at.elapsed() < Duration::from_secs(MCP_CACHE_TTL_SECS) {
            cached.specs.clone()
        } else {
            drop(cached);
            let result = fetch_mcp_tool_list(&client, endpoint, auth).await?;
            cache.insert(
                endpoint.to_string(),
                CachedMcpSpecs {
                    specs: result.clone(),
                    fetched_at: Instant::now(),
                },
            );
            result
        }
    } else {
        let result = fetch_mcp_tool_list(&client, endpoint, auth).await?;
        cache.insert(
            endpoint.to_string(),
            CachedMcpSpecs {
                specs: result.clone(),
                fetched_at: Instant::now(),
            },
        );
        result
    };

    let mut tools: Vec<Box<dyn Tool>> = Vec::new();
    let auth_for_closure: Option<ToolAuth> = auth.cloned();
    for tool_def in list_result.tools {
        let tool_name = tool_def.name.clone();
        let ep = endpoint.to_string();
        let http = client.clone();
        let auth_c = auth_for_closure.clone();

        let call_fn: Box<
            dyn Fn(
                    serde_json::Value,
                ) -> futures_util::future::BoxFuture<'static, anyhow::Result<String>>
                + Send
                + Sync,
        > = Box::new(move |args| {
            let name = tool_name.clone();
            let endpoint = ep.clone();
            let client = http.clone();
            let auth_inner = auth_c.clone();
            Box::pin(async move {
                call_mcp_tool(&client, &endpoint, &name, args, auth_inner.as_ref()).await
            })
        });

        tools.push(Box::new(McpToolWrapper::new(
            tool_def.name.clone(),
            tool_def,
            call_fn,
        )));
    }

    Ok(tools)
}

async fn fetch_mcp_tool_list(
    client: &reqwest::Client,
    endpoint: &str,
    auth: Option<&ToolAuth>,
) -> anyhow::Result<McpToolsListResult> {
    let init_req = JsonRpcRequest::new(
        1,
        "initialize",
        serde_json::json!({
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": { "name": "opend-node", "version": env!("CARGO_PKG_VERSION") }
        }),
    );

    let init_resp: JsonRpcResponse = apply_auth(client.post(endpoint).json(&init_req), auth)
        .send()
        .await?
        .json()
        .await?;

    if let Some(err) = init_resp.error {
        anyhow::bail!("MCP initialize error: {}", err.message);
    }

    let list_req = JsonRpcRequest::new(2, "tools/list", serde_json::json!({}));
    let list_resp: JsonRpcResponse = apply_auth(client.post(endpoint).json(&list_req), auth)
        .send()
        .await?
        .json()
        .await?;

    let result_value = list_resp
        .result
        .ok_or_else(|| anyhow::anyhow!("MCP tools/list returned no result"))?;

    let list_result: McpToolsListResult = serde_json::from_value(result_value)?;
    Ok(list_result)
}

async fn call_mcp_tool(
    client: &reqwest::Client,
    endpoint: &str,
    tool_name: &str,
    args: serde_json::Value,
    auth: Option<&ToolAuth>,
) -> anyhow::Result<String> {
    let req = JsonRpcRequest::new(
        0,
        "tools/call",
        serde_json::json!({
            "name": tool_name,
            "arguments": args,
        }),
    );

    let resp: JsonRpcResponse = apply_auth(client.post(endpoint).json(&req), auth)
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

// ---------------------------------------------------------------------------
// Built-in tools
// ---------------------------------------------------------------------------

fn resolve_builtin_tool(name: &str) -> Option<Box<dyn Tool>> {
    match name {
        "opend_kv_store" => Some(Box::new(KvStoreTool::new())),
        "opend_utils" => Some(Box::new(UtilsTool)),
        "opend_sleep" => Some(Box::new(SleepTool)),
        _ => None,
    }
}

// -- KV Store (task-scoped, 1MB cap) --

struct KvStoreTool {
    store: Arc<parking_lot::Mutex<std::collections::HashMap<String, String>>>,
}

impl KvStoreTool {
    fn new() -> Self {
        Self {
            store: Arc::new(parking_lot::Mutex::new(std::collections::HashMap::new())),
        }
    }
}

const KV_MAX_BYTES: usize = 1_048_576;

#[async_trait]
impl Tool for KvStoreTool {
    fn name(&self) -> &str {
        "opend_kv_store"
    }
    fn description(&self) -> &str {
        "Task-scoped key-value store. Actions: get, set, delete, list. Max total size 1MB."
    }
    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["get", "set", "delete", "list"] },
                "key": { "type": "string" },
                "value": { "type": "string" }
            },
            "required": ["action"]
        })
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let action = args["action"].as_str().unwrap_or("");
        let key = args["key"].as_str().unwrap_or("");
        let value = args["value"].as_str().unwrap_or("");

        let mut store = self.store.lock();
        match action {
            "get" => {
                let val = store.get(key).cloned().unwrap_or_default();
                Ok(ToolResult {
                    success: true,
                    output: val,
                    error: None,
                })
            }
            "set" => {
                let total: usize = store.values().map(|v| v.len()).sum::<usize>()
                    + key.len()
                    + value.len();
                if total > KV_MAX_BYTES {
                    return Ok(ToolResult {
                        success: false,
                        output: String::new(),
                        error: Some("KV store size limit exceeded (1MB)".into()),
                    });
                }
                store.insert(key.to_string(), value.to_string());
                Ok(ToolResult {
                    success: true,
                    output: "stored".into(),
                    error: None,
                })
            }
            "delete" => {
                store.remove(key);
                Ok(ToolResult {
                    success: true,
                    output: "deleted".into(),
                    error: None,
                })
            }
            "list" => {
                let keys: Vec<&str> = store.keys().map(|k| k.as_str()).collect();
                Ok(ToolResult {
                    success: true,
                    output: serde_json::to_string(&keys)?,
                    error: None,
                })
            }
            _ => Ok(ToolResult {
                success: false,
                output: String::new(),
                error: Some(format!("Unknown action: {action}")),
            }),
        }
    }
}

// -- Utils tool --

struct UtilsTool;

#[async_trait]
impl Tool for UtilsTool {
    fn name(&self) -> &str {
        "opend_utils"
    }
    fn description(&self) -> &str {
        "Utility functions: json_parse, base64_encode, base64_decode, time_now, hash_sha256"
    }
    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["json_parse", "base64_encode", "base64_decode", "time_now", "hash_sha256"] },
                "input": { "type": "string" }
            },
            "required": ["action"]
        })
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let action = args["action"].as_str().unwrap_or("");
        let input = args["input"].as_str().unwrap_or("");

        match action {
            "json_parse" => match serde_json::from_str::<serde_json::Value>(input) {
                Ok(v) => Ok(ToolResult {
                    success: true,
                    output: serde_json::to_string_pretty(&v)?,
                    error: None,
                }),
                Err(e) => Ok(ToolResult {
                    success: false,
                    output: String::new(),
                    error: Some(format!("JSON parse error: {e}")),
                }),
            },
            "base64_encode" => {
                use base64::Engine;
                Ok(ToolResult {
                    success: true,
                    output: base64::engine::general_purpose::STANDARD.encode(input),
                    error: None,
                })
            }
            "base64_decode" => {
                use base64::Engine;
                match base64::engine::general_purpose::STANDARD.decode(input) {
                    Ok(bytes) => Ok(ToolResult {
                        success: true,
                        output: String::from_utf8_lossy(&bytes).to_string(),
                        error: None,
                    }),
                    Err(e) => Ok(ToolResult {
                        success: false,
                        output: String::new(),
                        error: Some(format!("Base64 decode error: {e}")),
                    }),
                }
            }
            "time_now" => Ok(ToolResult {
                success: true,
                output: chrono::Utc::now().to_rfc3339(),
                error: None,
            }),
            "hash_sha256" => {
                use sha2::Digest;
                let hash = sha2::Sha256::digest(input.as_bytes());
                let hex_str: String = hash.iter().map(|b| format!("{b:02x}")).collect();
                Ok(ToolResult {
                    success: true,
                    output: hex_str,
                    error: None,
                })
            }
            _ => Ok(ToolResult {
                success: false,
                output: String::new(),
                error: Some(format!("Unknown action: {action}")),
            }),
        }
    }
}

// -- Sleep tool (bounded by 30s) --

struct SleepTool;

const MAX_SLEEP_SECS: u64 = 30;

#[async_trait]
impl Tool for SleepTool {
    fn name(&self) -> &str {
        "opend_sleep"
    }
    fn description(&self) -> &str {
        "Sleep for a number of seconds (max 30s). Useful for polling or rate-limit backoff."
    }
    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "seconds": { "type": "number", "minimum": 0, "maximum": 30 }
            },
            "required": ["seconds"]
        })
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let secs = args["seconds"]
            .as_f64()
            .unwrap_or(1.0)
            .min(MAX_SLEEP_SECS as f64)
            .max(0.0);
        tokio::time::sleep(Duration::from_secs_f64(secs)).await;
        Ok(ToolResult {
            success: true,
            output: format!("Slept for {secs:.1}s"),
            error: None,
        })
    }
}

// -- HTTP Tool --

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
            format!(
                "{}/{}",
                self.endpoint.trim_end_matches('/'),
                path.trim_start_matches('/')
            )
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

        let response = request
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("HTTP request failed: {}", e))?;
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
    async fn resolve_builtin_kv_store() {
        let pool = ToolPool::new();
        let configs = vec![ToolConfig::BuiltIn {
            name: "opend_kv_store".into(),
        }];
        let tools = pool.resolve_tools("test-agent", &configs).await;
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name(), "opend_kv_store");
    }

    #[tokio::test]
    async fn resolve_builtin_unknown_skipped() {
        let pool = ToolPool::new();
        let configs = vec![ToolConfig::BuiltIn {
            name: "nonexistent".into(),
        }];
        let tools = pool.resolve_tools("test-agent", &configs).await;
        assert!(tools.is_empty());
    }

    #[tokio::test]
    async fn kv_store_operations() {
        let tool = KvStoreTool::new();
        let set_result = tool
            .execute(serde_json::json!({"action": "set", "key": "foo", "value": "bar"}))
            .await
            .unwrap();
        assert!(set_result.success);

        let get_result = tool
            .execute(serde_json::json!({"action": "get", "key": "foo"}))
            .await
            .unwrap();
        assert_eq!(get_result.output, "bar");

        let list_result = tool
            .execute(serde_json::json!({"action": "list"}))
            .await
            .unwrap();
        assert!(list_result.output.contains("foo"));

        let del_result = tool
            .execute(serde_json::json!({"action": "delete", "key": "foo"}))
            .await
            .unwrap();
        assert!(del_result.success);

        let get_result = tool
            .execute(serde_json::json!({"action": "get", "key": "foo"}))
            .await
            .unwrap();
        assert_eq!(get_result.output, "");
    }

    #[tokio::test]
    async fn utils_tool_time_now() {
        let tool = UtilsTool;
        let result = tool
            .execute(serde_json::json!({"action": "time_now"}))
            .await
            .unwrap();
        assert!(result.success);
        assert!(result.output.contains("T"));
    }

    #[tokio::test]
    async fn utils_tool_hash_sha256() {
        let tool = UtilsTool;
        let result = tool
            .execute(serde_json::json!({"action": "hash_sha256", "input": "hello"}))
            .await
            .unwrap();
        assert!(result.success);
        assert_eq!(result.output.len(), 64);
    }

    #[tokio::test]
    async fn utils_tool_base64_roundtrip() {
        let tool = UtilsTool;
        let enc = tool
            .execute(serde_json::json!({"action": "base64_encode", "input": "hello world"}))
            .await
            .unwrap();
        assert!(enc.success);

        let dec = tool
            .execute(serde_json::json!({"action": "base64_decode", "input": enc.output}))
            .await
            .unwrap();
        assert_eq!(dec.output, "hello world");
    }

    #[tokio::test]
    async fn sleep_tool_bounded() {
        let tool = SleepTool;
        let start = std::time::Instant::now();
        let result = tool
            .execute(serde_json::json!({"seconds": 0.1}))
            .await
            .unwrap();
        assert!(result.success);
        assert!(start.elapsed().as_millis() >= 80);
    }

    #[test]
    fn resolve_builtin_utils_by_name() {
        assert!(resolve_builtin_tool("opend_utils").is_some());
        assert!(resolve_builtin_tool("opend_sleep").is_some());
        assert!(resolve_builtin_tool("nonexistent").is_none());
    }

    #[tokio::test]
    async fn kv_store_size_limit() {
        let tool = KvStoreTool::new();
        let big_value = "x".repeat(KV_MAX_BYTES + 1);
        let result = tool
            .execute(serde_json::json!({"action": "set", "key": "big", "value": big_value}))
            .await
            .unwrap();
        assert!(!result.success);
        assert!(result.error.as_deref().unwrap().contains("size limit"));
    }

    #[tokio::test]
    async fn utils_tool_json_parse() {
        let tool = UtilsTool;

        let valid = tool
            .execute(serde_json::json!({"action": "json_parse", "input": r#"{"a":1,"b":"two"}"#}))
            .await
            .unwrap();
        assert!(valid.success);
        let parsed: serde_json::Value = serde_json::from_str(&valid.output).unwrap();
        assert_eq!(parsed["a"], 1);
        assert_eq!(parsed["b"], "two");

        let invalid = tool
            .execute(serde_json::json!({"action": "json_parse", "input": "{not valid json}"}))
            .await
            .unwrap();
        assert!(!invalid.success);
        assert!(invalid.error.as_deref().unwrap().contains("JSON parse error"));
    }
}
