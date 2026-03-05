use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use tokio_util::sync::CancellationToken;

use crate::hooks::ExecutionHooks;
use crate::providers::{ChatMessage, ChatRequest, Provider};
use crate::tools::{Tool, ToolResult, ToolSpec};

pub struct ExecutionConfig {
    pub provider_name: String,
    pub model: String,
    pub temperature: f64,
    pub max_iterations: usize,
    pub cancellation_token: Option<CancellationToken>,
    pub hooks: Option<Arc<dyn ExecutionHooks>>,
    pub system_prompt: Option<String>,
}

impl Default for ExecutionConfig {
    fn default() -> Self {
        Self {
            provider_name: "unknown".into(),
            model: "unknown".into(),
            temperature: 0.7,
            max_iterations: 20,
            cancellation_token: None,
            hooks: None,
            system_prompt: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExecutionOutput {
    pub result_text: String,
    pub total_input_tokens: u64,
    pub total_output_tokens: u64,
    pub total_tool_calls: u32,
    pub total_llm_calls: u32,
    pub total_duration: Duration,
    pub iterations: u32,
}

/// Run the agent execution loop: LLM -> parse tool calls -> execute -> repeat.
///
/// This is the core of the opend execution engine, adapted from ZeroClaw's
/// `run_tool_call_loop`. It takes a provider, tools, intent+inputs, and
/// loops until the LLM produces a final text response with no tool calls.
pub async fn run_execution(
    provider: &dyn Provider,
    tools: &[Box<dyn Tool>],
    intent: &str,
    inputs: &serde_json::Value,
    config: ExecutionConfig,
) -> Result<ExecutionOutput> {
    let start = Instant::now();
    let mut history = Vec::new();
    let mut total_input_tokens: u64 = 0;
    let mut total_output_tokens: u64 = 0;
    let mut total_tool_calls: u32 = 0;
    let mut total_llm_calls: u32 = 0;

    let system_prompt = config.system_prompt.clone().unwrap_or_else(|| {
        format!(
            "You are an AI agent executing a task. Complete the following intent using the available tools.\n\
             Intent: {intent}\n\
             Inputs: {}",
            serde_json::to_string(inputs).unwrap_or_default()
        )
    });
    history.push(ChatMessage::system(&system_prompt));
    history.push(ChatMessage::user(intent));

    let tool_specs: Vec<ToolSpec> = tools.iter().map(|t| t.spec()).collect();

    for iteration in 0..config.max_iterations {
        if let Some(ref token) = config.cancellation_token {
            if token.is_cancelled() {
                anyhow::bail!("Execution cancelled");
            }
        }

        if let Some(ref hooks) = config.hooks {
            hooks.pre_llm_call(&history).await?;
        }

        let request = ChatRequest {
            messages: &history,
            tools: if tool_specs.is_empty() {
                None
            } else {
                Some(&tool_specs)
            },
        };

        let response = provider
            .chat(request, &config.model, config.temperature)
            .await?;
        total_llm_calls += 1;

        if let Some(ref usage) = response.usage {
            total_input_tokens += usage.input_tokens.unwrap_or(0);
            total_output_tokens += usage.output_tokens.unwrap_or(0);
        }

        if let Some(ref hooks) = config.hooks {
            hooks.post_llm_call(&response).await?;
        }

        if !response.has_tool_calls() {
            let result_text = response.text.clone().unwrap_or_default();
            if !result_text.is_empty() {
                return Ok(ExecutionOutput {
                    result_text,
                    total_input_tokens,
                    total_output_tokens,
                    total_tool_calls,
                    total_llm_calls,
                    total_duration: start.elapsed(),
                    iterations: iteration as u32 + 1,
                });
            }
        }

        if let Some(text) = &response.text {
            if !text.is_empty() {
                history.push(ChatMessage::assistant(text));
            }
        }

        for tool_call in &response.tool_calls {
            if let Some(ref hooks) = config.hooks {
                let args: serde_json::Value =
                    serde_json::from_str(&tool_call.arguments).unwrap_or(serde_json::Value::Null);
                hooks.pre_tool_call(&tool_call.name, &args).await?;
            }
        }

        let tool_futures: Vec<_> = response
            .tool_calls
            .iter()
            .map(|tc| {
                let tool = tools.iter().find(|t| t.name() == tc.name);
                let args: serde_json::Value = serde_json::from_str(&tc.arguments)
                    .unwrap_or(serde_json::Value::Object(Default::default()));
                async move {
                    match tool {
                        Some(t) => t.execute(args).await.unwrap_or_else(|e| ToolResult {
                            success: false,
                            output: String::new(),
                            error: Some(e.to_string()),
                        }),
                        None => ToolResult {
                            success: false,
                            output: String::new(),
                            error: Some(format!("Tool '{}' not found", tc.name)),
                        },
                    }
                }
            })
            .collect();

        let results = futures_util::future::join_all(tool_futures).await;

        for (tc, result) in response.tool_calls.iter().zip(results.into_iter()) {
            total_tool_calls += 1;

            if let Some(ref hooks) = config.hooks {
                hooks.post_tool_call(&tc.name, &result).await?;
            }

            let result_content = if result.success {
                result.output
            } else {
                format!(
                    "Error: {}",
                    result.error.unwrap_or_else(|| "unknown error".into())
                )
            };
            history.push(ChatMessage::tool(&result_content));
        }

        if let Some(ref hooks) = config.hooks {
            hooks.on_iteration_end(iteration as u32).await?;
        }
    }

    let result_text = history
        .iter()
        .rev()
        .find(|m| m.role == "assistant")
        .map(|m| m.content.clone())
        .unwrap_or_else(|| "Max iterations reached without final response".into());

    Ok(ExecutionOutput {
        result_text,
        total_input_tokens,
        total_output_tokens,
        total_tool_calls,
        total_llm_calls,
        total_duration: start.elapsed(),
        iterations: config.max_iterations as u32,
    })
}
