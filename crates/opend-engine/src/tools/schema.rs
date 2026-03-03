use serde_json::Value;

/// Provider-specific schema cleaning strategies.
///
/// Different LLM providers have different levels of JSON Schema support.
/// This module normalizes tool schemas to be compatible with each provider's
/// function calling API.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchemaStrategy {
    OpenAI,
    Anthropic,
    Gemini,
    Permissive,
}

const OPENAI_UNSUPPORTED: &[&str] = &[
    "additionalProperties",
    "$schema",
    "id",
    "$ref",
    "$defs",
    "examples",
];
const GEMINI_UNSUPPORTED: &[&str] = &[
    "additionalProperties",
    "$schema",
    "id",
    "$ref",
    "$defs",
    "examples",
    "default",
    "title",
    "format",
];
const ANTHROPIC_UNSUPPORTED: &[&str] = &["$schema", "id", "$ref", "$defs"];

/// Clean a JSON schema using the specified provider strategy.
pub fn clean_schema_for(schema: &Value, strategy: SchemaStrategy) -> Value {
    let unsupported: &[&str] = match strategy {
        SchemaStrategy::OpenAI => OPENAI_UNSUPPORTED,
        SchemaStrategy::Gemini => GEMINI_UNSUPPORTED,
        SchemaStrategy::Anthropic => ANTHROPIC_UNSUPPORTED,
        SchemaStrategy::Permissive => &["$schema", "id"],
    };
    strip_keys(schema, unsupported)
}

/// Clean a JSON schema with default (OpenAI) strategy.
pub fn clean_schema(schema: &Value) -> Value {
    clean_schema_for(schema, SchemaStrategy::OpenAI)
}

fn strip_keys(schema: &Value, unsupported: &[&str]) -> Value {
    match schema {
        Value::Object(map) => {
            let mut cleaned = serde_json::Map::new();
            for (key, value) in map {
                if unsupported.contains(&key.as_str()) {
                    continue;
                }
                cleaned.insert(key.clone(), strip_keys(value, unsupported));
            }
            Value::Object(cleaned)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(|v| strip_keys(v, unsupported)).collect()),
        other => other.clone(),
    }
}

/// Detect the best schema strategy from a provider name string.
pub fn strategy_for_provider(provider: &str) -> SchemaStrategy {
    let lower = provider.to_ascii_lowercase();
    if lower.contains("gemini") || lower.contains("google") {
        SchemaStrategy::Gemini
    } else if lower.contains("anthropic") || lower.contains("claude") {
        SchemaStrategy::Anthropic
    } else if lower.contains("openai") || lower.contains("gpt") {
        SchemaStrategy::OpenAI
    } else {
        SchemaStrategy::Permissive
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn openai_strips_additional_properties() {
        let schema = json!({
            "type": "object",
            "properties": { "name": { "type": "string" } },
            "additionalProperties": false,
            "$schema": "http://json-schema.org/draft-07/schema#"
        });
        let cleaned = clean_schema(&schema);
        assert!(cleaned.get("additionalProperties").is_none());
        assert!(cleaned.get("$schema").is_none());
        assert!(cleaned.get("properties").is_some());
    }

    #[test]
    fn gemini_strips_format_and_default() {
        let schema = json!({
            "type": "object",
            "properties": {
                "date": { "type": "string", "format": "date-time", "default": "now", "title": "Date" }
            }
        });
        let cleaned = clean_schema_for(&schema, SchemaStrategy::Gemini);
        let props = &cleaned["properties"]["date"];
        assert!(props.get("format").is_none());
        assert!(props.get("default").is_none());
        assert!(props.get("title").is_none());
        assert_eq!(props["type"], "string");
    }

    #[test]
    fn anthropic_keeps_format() {
        let schema = json!({
            "type": "string",
            "format": "date-time",
            "$ref": "#/definitions/MyType"
        });
        let cleaned = clean_schema_for(&schema, SchemaStrategy::Anthropic);
        assert!(cleaned.get("format").is_some());
        assert!(cleaned.get("$ref").is_none());
    }

    #[test]
    fn strategy_detection() {
        assert_eq!(strategy_for_provider("openai"), SchemaStrategy::OpenAI);
        assert_eq!(strategy_for_provider("gpt-4o"), SchemaStrategy::OpenAI);
        assert_eq!(
            strategy_for_provider("anthropic"),
            SchemaStrategy::Anthropic
        );
        assert_eq!(strategy_for_provider("claude-3"), SchemaStrategy::Anthropic);
        assert_eq!(strategy_for_provider("gemini-pro"), SchemaStrategy::Gemini);
        assert_eq!(strategy_for_provider("google-ai"), SchemaStrategy::Gemini);
        assert_eq!(strategy_for_provider("ollama"), SchemaStrategy::Permissive);
    }
}
