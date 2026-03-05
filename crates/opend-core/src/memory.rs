use serde_json::Value;

use crate::config::{MemoryConfig, StrategyKind};

/// Extract `_memory` from inputs, apply context strategy, and return
/// the processed memory alongside cleaned inputs.
pub fn process_memory(inputs: &Value, config: &MemoryConfig) -> (Value, Option<Value>) {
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

    let processed = apply_strategy(&memory, config);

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

fn apply_strategy(memory: &Value, config: &MemoryConfig) -> Value {
    match config.strategy {
        StrategyKind::Passthrough => memory.clone(),
        StrategyKind::Truncate => match memory.as_array() {
            Some(arr) if arr.len() > config.max_entries => {
                Value::Array(arr[arr.len() - config.max_entries..].to_vec())
            }
            _ => memory.clone(),
        },
        StrategyKind::RollingSummary => match memory.as_array() {
            Some(arr) if arr.len() > config.keep_first + config.keep_last => {
                let mut result = arr[..config.keep_first].to_vec();
                result.push(serde_json::json!({
                    "_summarized": true,
                    "skipped": arr.len() - config.keep_first - config.keep_last,
                }));
                result.extend_from_slice(&arr[arr.len() - config.keep_last..]);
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
        let config = MemoryConfig::default();
        let (clean, mem) = process_memory(&inputs, &config);
        assert_eq!(clean, inputs);
        assert!(mem.is_none());
    }

    #[test]
    fn passthrough_with_memory() {
        let inputs = serde_json::json!({
            "query": "hello",
            "_memory": [{"role": "user", "content": "hi"}]
        });
        let config = MemoryConfig::default();
        let (clean, mem) = process_memory(&inputs, &config);
        assert!(clean.get("_memory").is_none());
        assert_eq!(clean["query"], "hello");
        assert!(mem.is_some());
        assert_eq!(mem.unwrap().as_array().unwrap().len(), 1);
    }

    #[test]
    fn truncate_strategy() {
        let memory: Vec<Value> = (0..10).map(|i| serde_json::json!({"msg": i})).collect();
        let inputs = serde_json::json!({"_memory": memory, "q": "test"});
        let config = MemoryConfig {
            strategy: StrategyKind::Truncate,
            max_entries: 3,
            ..Default::default()
        };
        let (_, mem) = process_memory(&inputs, &config);
        let arr = mem.unwrap();
        assert_eq!(arr.as_array().unwrap().len(), 3);
        assert_eq!(arr[0]["msg"], 7);
    }

    #[test]
    fn rolling_summary_strategy() {
        let memory: Vec<Value> = (0..10).map(|i| serde_json::json!({"msg": i})).collect();
        let inputs = serde_json::json!({"_memory": memory});
        let config = MemoryConfig {
            strategy: StrategyKind::RollingSummary,
            keep_first: 2,
            keep_last: 2,
            ..Default::default()
        };
        let (_, mem) = process_memory(&inputs, &config);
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
