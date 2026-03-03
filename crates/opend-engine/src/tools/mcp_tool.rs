use async_trait::async_trait;

use super::mcp_protocol::McpToolDef;
use super::traits::{Tool, ToolResult};

/// Wraps an MCP tool definition as a opend-engine `Tool`.
/// The actual MCP call is delegated to a `McpCallFn` closure,
/// allowing the caller to provide the transport.
pub struct McpToolWrapper {
    prefixed_name: String,
    description: String,
    input_schema: serde_json::Value,
    call_fn: Box<
        dyn Fn(
                serde_json::Value,
            ) -> futures_util::future::BoxFuture<'static, anyhow::Result<String>>
            + Send
            + Sync,
    >,
}

impl McpToolWrapper {
    pub fn new(
        prefixed_name: String,
        def: McpToolDef,
        call_fn: Box<
            dyn Fn(
                    serde_json::Value,
                )
                    -> futures_util::future::BoxFuture<'static, anyhow::Result<String>>
                + Send
                + Sync,
        >,
    ) -> Self {
        let description = def.description.unwrap_or_else(|| "MCP tool".to_string());
        Self {
            prefixed_name,
            description,
            input_schema: def.input_schema,
            call_fn,
        }
    }
}

#[async_trait]
impl Tool for McpToolWrapper {
    fn name(&self) -> &str {
        &self.prefixed_name
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn parameters_schema(&self) -> serde_json::Value {
        self.input_schema.clone()
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        match (self.call_fn)(args).await {
            Ok(output) => Ok(ToolResult {
                success: true,
                output,
                error: None,
            }),
            Err(e) => Ok(ToolResult {
                success: false,
                output: String::new(),
                error: Some(e.to_string()),
            }),
        }
    }
}
