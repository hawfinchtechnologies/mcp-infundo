use serde_json::Value;

pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 4096;

pub fn parse_max_output_bytes(raw: Option<&str>) -> usize {
    raw.and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(DEFAULT_MAX_OUTPUT_BYTES)
}

pub fn truncate_json(value: &Value, max_bytes: usize) -> (Value, bool) {
    let serialized = match serde_json::to_string(value) {
        Ok(s) => s,
        Err(_) => return (value.clone(), false),
    };

    if serialized.len() <= max_bytes {
        return (value.clone(), false);
    }

    match value {
        Value::String(s) => {
            let take_len = max_bytes.saturating_sub(32);
            let truncated_str: String = s.chars().take(take_len).collect();
            (
                serde_json::json!({
                    "truncated": true,
                    "content": format!("{}... [TRUNCATED]", truncated_str),
                    "original_length": s.len()
                }),
                true,
            )
        }
        Value::Array(arr) => {
            let mut result = Vec::new();
            let mut current_size = 2; // "[]"
            for item in arr {
                let item_str = serde_json::to_string(item).unwrap_or_default();
                if current_size + item_str.len() + 1 > max_bytes {
                    break;
                }
                current_size += item_str.len() + 1;
                result.push(item.clone());
            }
            (
                serde_json::json!({
                    "truncated": true,
                    "items": result,
                    "shown_count": result.len(),
                    "total_count": arr.len()
                }),
                true,
            )
        }
        Value::Object(map) => {
            let mut partial = serde_json::Map::new();
            let mut current_size = 96; // reserve overhead for metadata wrapper
            for (k, v) in map {
                let entry_size =
                    k.len() + serde_json::to_string(v).map(|s| s.len()).unwrap_or(0) + 4;
                if current_size + entry_size <= max_bytes {
                    current_size += entry_size;
                    partial.insert(k.clone(), v.clone());
                } else {
                    let remaining = max_bytes.saturating_sub(current_size + k.len() + 16);
                    if remaining >= 64 {
                        let (sub_val, _) = truncate_json(v, remaining);
                        let sub_size = k.len()
                            + serde_json::to_string(&sub_val)
                                .map(|s| s.len())
                                .unwrap_or(0)
                            + 4;
                        if current_size + sub_size <= max_bytes {
                            current_size += sub_size;
                            partial.insert(k.clone(), sub_val);
                        }
                    }
                }
            }
            let shown_keys = partial.len();
            (
                serde_json::json!({
                    "truncated": true,
                    "data": Value::Object(partial),
                    "shown_keys": shown_keys,
                    "total_keys": map.len(),
                    "message": "Output truncated due to context budget limits"
                }),
                true,
            )
        }
        _ => (
            serde_json::json!({
                "truncated": true,
                "message": "Output truncated due to context budget limits"
            }),
            true,
        ),
    }
}
