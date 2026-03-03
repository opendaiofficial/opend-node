use serde_json::Value;

/// Context strategy for handling dApp-provided `_memory` in inputs.
///
/// The node does NOT store memory persistently; it processes the context
/// provided by the dApp and returns updated memory in the result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextStrategy {
    /// Keep all memory entries unchanged.
    Passthrough,
    /// Keep only the last N entries.
    Truncate { max_entries: usize },
    /// Summarize via rolling window (keeps first + last N).
    RollingSummary { keep_first: usize, keep_last: usize },
}

impl Default for ContextStrategy {
    fn default() -> Self {
        Self::Passthrough
    }
}

/// Extract `_memory` from inputs, apply context strategy, and return
/// the processed memory alongside cleaned inputs.
pub fn process_memory(inputs: &Value, strategy: ContextStrategy) -> (Value, Option<Value>) {
    let obj = match inputs.as_object() {
        Some(o) => o,
        None => return (inputs.clone(), None),
    };

    let memory = match obj.get("_memory") {
        Some(m) => m.clone(),
        None => return (inputs.clone(), None),
    };

    let mut clean_inputs = obj.clone();
    clean_inputs.remove("_memory");

    let processed = apply_strategy(&memory, strategy);

    (Value::Object(clean_inputs), Some(processed))
}

/// Re-attach updated memory to the execution result.
pub fn attach_memory(result: &Value, memory: Option<Value>) -> Value {
    let memory = match memory {
        Some(m) => m,
        None => return result.clone(),
    };

    match result.as_object() {
        Some(obj) => {
            let mut out = obj.clone();
            out.insert("_memory".to_string(), memory);
            Value::Object(out)
        }
        None => {
            serde_json::json!({
                "result": result,
                "_memory": memory,
            })
        }
    }
}

fn apply_strategy(memory: &Value, strategy: ContextStrategy) -> Value {
    match strategy {
        ContextStrategy::Passthrough => memory.clone(),
        ContextStrategy::Truncate { max_entries } => match memory.as_array() {
            Some(arr) if arr.len() > max_entries => {
                Value::Array(arr[arr.len() - max_entries..].to_vec())
            }
            _ => memory.clone(),
        },
        ContextStrategy::RollingSummary {
            keep_first,
            keep_last,
        } => match memory.as_array() {
            Some(arr) if arr.len() > keep_first + keep_last => {
                let mut result = arr[..keep_first].to_vec();
                result.push(serde_json::json!({
                    "_summarized": true,
                    "skipped": arr.len() - keep_first - keep_last,
                }));
                result.extend_from_slice(&arr[arr.len() - keep_last..]);
                Value::Array(result)
            }
            _ => memory.clone(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passthrough_no_memory() {
        let inputs = serde_json::json!({"query": "hello"});
        let (clean, mem) = process_memory(&inputs, ContextStrategy::Passthrough);
        assert_eq!(clean, inputs);
        assert!(mem.is_none());
    }

    #[test]
    fn passthrough_with_memory() {
        let inputs = serde_json::json!({
            "query": "hello",
            "_memory": [{"role": "user", "content": "hi"}]
        });
        let (clean, mem) = process_memory(&inputs, ContextStrategy::Passthrough);
        assert!(clean.get("_memory").is_none());
        assert_eq!(clean["query"], "hello");
        assert!(mem.is_some());
        assert_eq!(mem.unwrap().as_array().unwrap().len(), 1);
    }

    #[test]
    fn truncate_strategy() {
        let memory: Vec<Value> = (0..10).map(|i| serde_json::json!({"msg": i})).collect();
        let inputs = serde_json::json!({"_memory": memory, "q": "test"});
        let (_, mem) = process_memory(&inputs, ContextStrategy::Truncate { max_entries: 3 });
        let arr = mem.unwrap();
        assert_eq!(arr.as_array().unwrap().len(), 3);
        assert_eq!(arr[0]["msg"], 7);
    }

    #[test]
    fn rolling_summary_strategy() {
        let memory: Vec<Value> = (0..10).map(|i| serde_json::json!({"msg": i})).collect();
        let inputs = serde_json::json!({"_memory": memory});
        let (_, mem) = process_memory(
            &inputs,
            ContextStrategy::RollingSummary {
                keep_first: 2,
                keep_last: 2,
            },
        );
        let arr = mem.unwrap();
        let a = arr.as_array().unwrap();
        assert_eq!(a[0]["msg"], 0);
        assert_eq!(a[1]["msg"], 1);
        assert_eq!(a[2]["_summarized"], true);
        assert_eq!(a[3]["msg"], 8);
        assert_eq!(a[4]["msg"], 9);
    }

    #[test]
    fn attach_memory_to_result() {
        let result = serde_json::json!({"answer": "42"});
        let memory = serde_json::json!([{"role": "assistant", "content": "42"}]);
        let out = attach_memory(&result, Some(memory));
        assert_eq!(out["answer"], "42");
        assert!(out["_memory"].is_array());
    }
}
