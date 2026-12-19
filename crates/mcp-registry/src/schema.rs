use hex;
use serde_json::Value;
use sha2::{Digest, Sha256};

pub fn compute_schema_hash(schema: &Value) -> String {
    let canonical = serde_json::to_string(schema).unwrap_or_default();
    let mut hasher = Sha256::new();
    hasher.update(canonical.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn compact_schema(schema: &Value) -> Value {
    match schema {
        Value::Object(map) => {
            let mut pruned = serde_json::Map::new();
            for (k, v) in map {
                // Strip metadata fields that local models do not need
                if k == "$schema" || k == "title" || k == "examples" || k == "default" {
                    continue;
                }
                pruned.insert(k.clone(), compact_schema(v));
            }
            Value::Object(pruned)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(compact_schema).collect()),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_compact_schema_pruning() {
        let raw = json!({
            "$schema": "http://json-schema.org/draft-07/schema#",
            "title": "GenerateImageParams",
            "type": "object",
            "properties": {
                "prompt": {
                    "type": "string",
                    "description": "Image prompt",
                    "examples": ["cat", "dog"]
                }
            },
            "required": ["prompt"]
        });

        let compacted = compact_schema(&raw);
        assert!(compacted.get("$schema").is_none());
        assert!(compacted.get("title").is_none());
        assert!(compacted["properties"]["prompt"].get("examples").is_none());
        assert_eq!(compacted["properties"]["prompt"]["type"], "string");
    }

    #[test]
    fn test_compute_schema_hash() {
        let s1 = json!({"type": "string"});
        let s2 = json!({"type": "string"});
        assert_eq!(compute_schema_hash(&s1), compute_schema_hash(&s2));
    }
}
