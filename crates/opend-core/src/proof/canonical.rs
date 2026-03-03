use sha3::{Digest, Keccak256};

/// Compute canonical hash of a serializable value.
/// Uses sorted-key JSON encoding for determinism.
pub fn canonical_hash<T: serde::Serialize>(value: &T) -> anyhow::Result<[u8; 32]> {
    let json = serde_json::to_value(value)?;
    let canonical = canonical_json(&json);
    let hash: [u8; 32] = Keccak256::digest(canonical.as_bytes()).into();
    Ok(hash)
}

fn canonical_json(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let entries: Vec<String> = keys
                .iter()
                .map(|k| {
                    format!(
                        "{}:{}",
                        serde_json::to_string(k).unwrap(),
                        canonical_json(&map[*k])
                    )
                })
                .collect();
            format!("{{{}}}", entries.join(","))
        }
        serde_json::Value::Array(arr) => {
            let entries: Vec<String> = arr.iter().map(canonical_json).collect();
            format!("[{}]", entries.join(","))
        }
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn canonical_hash_deterministic() {
        let v1 = json!({"b": 2, "a": 1});
        let v2 = json!({"a": 1, "b": 2});
        let h1 = canonical_hash(&v1).unwrap();
        let h2 = canonical_hash(&v2).unwrap();
        assert_eq!(h1, h2);
    }

    #[test]
    fn canonical_json_sorted_keys() {
        let v = json!({"z": 1, "a": 2, "m": 3});
        let s = canonical_json(&v);
        assert_eq!(s, r#"{"a":2,"m":3,"z":1}"#);
    }
}
