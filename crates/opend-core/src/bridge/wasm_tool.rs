use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use async_trait::async_trait;
use extism::{Manifest, Plugin, Wasm};
use opend_engine::tools::{Tool, ToolResult, ToolSpec};

pub struct WasmTool {
    plugin: Mutex<Plugin>,
    spec: ToolSpec,
}

impl WasmTool {
    pub fn load(
        path: &Path,
        allowed_hosts: &[String],
        allowed_paths: &HashMap<String, String>,
        _max_memory_mb: u32,
    ) -> anyhow::Result<Self> {
        let wasm = Wasm::file(path);
        let mut manifest = Manifest::new([wasm]);

        if !allowed_hosts.is_empty() {
            manifest = manifest.with_allowed_hosts(allowed_hosts.iter().cloned());
        }
        for (guest, host) in allowed_paths {
            manifest = manifest.with_allowed_path(host.clone(), guest);
        }

        let mut plugin = Plugin::new(&manifest, [], true)
            .map_err(|e| anyhow::anyhow!("Failed to load WASM plugin from {}: {}", path.display(), e))?;

        let spec = match plugin.call::<&str, String>("describe", "") {
            Ok(json_str) => {
                let desc: serde_json::Value = serde_json::from_str(&json_str)
                    .map_err(|e| anyhow::anyhow!("WASM describe() returned invalid JSON: {}", e))?;
                ToolSpec {
                    name: desc["name"]
                        .as_str()
                        .unwrap_or("wasm_tool")
                        .to_string(),
                    description: desc["description"]
                        .as_str()
                        .unwrap_or("A WASM tool")
                        .to_string(),
                    parameters: desc
                        .get("parameters_schema")
                        .cloned()
                        .unwrap_or_else(|| serde_json::json!({"type": "object"})),
                }
            }
            Err(_) => {
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("wasm_tool");
                ToolSpec {
                    name: stem.to_string(),
                    description: format!("WASM tool loaded from {}", path.display()),
                    parameters: serde_json::json!({"type": "object"}),
                }
            }
        };

        Ok(Self {
            plugin: Mutex::new(plugin),
            spec,
        })
    }
}

#[async_trait]
impl Tool for WasmTool {
    fn name(&self) -> &str {
        &self.spec.name
    }

    fn description(&self) -> &str {
        &self.spec.description
    }

    fn parameters_schema(&self) -> serde_json::Value {
        self.spec.parameters.clone()
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let input = serde_json::to_string(&args)?;
        let mut plugin = self
            .plugin
            .lock()
            .map_err(|e| anyhow::anyhow!("WASM plugin lock poisoned: {}", e))?;

        match plugin.call::<&str, String>("execute", &input) {
            Ok(output_json) => {
                let output: serde_json::Value =
                    serde_json::from_str(&output_json).unwrap_or(serde_json::json!({"output": output_json}));
                let success = output
                    .get("success")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let out_str = output
                    .get("output")
                    .map(|v| {
                        if v.is_string() {
                            v.as_str().unwrap_or("").to_string()
                        } else {
                            v.to_string()
                        }
                    })
                    .unwrap_or_else(|| output_json);
                let error = output
                    .get("error")
                    .and_then(|v| v.as_str())
                    .map(String::from);
                Ok(ToolResult {
                    success,
                    output: out_str,
                    error,
                })
            }
            Err(e) => Ok(ToolResult {
                success: false,
                output: String::new(),
                error: Some(format!("WASM execution error: {}", e)),
            }),
        }
    }
}
