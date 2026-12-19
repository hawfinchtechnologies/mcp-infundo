use serde_json::Value;

const SECRET_KEY_HINTS: &[&str] = &[
    "password",
    "passwd",
    "secret",
    "token",
    "api_key",
    "apikey",
    "authorization",
    "private_key",
    "credential",
];

/// Replaces values of secret-looking object keys AND string values matching common secret shapes.
pub fn redact_secrets(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| {
                    let lower = k.to_lowercase();
                    // Numeric/boolean values under "token"-style keys (e.g. `max_tokens`,
                    // `token_count`) are counters, not secrets.
                    let is_counter = lower.contains("token") && (v.is_number() || v.is_boolean());
                    if !is_counter && SECRET_KEY_HINTS.iter().any(|h| lower.contains(h)) {
                        (k.clone(), Value::String("[REDACTED]".into()))
                    } else {
                        (k.clone(), redact_secrets(v))
                    }
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(redact_secrets).collect()),
        Value::String(s) => Value::String(redact_string_value(s)),
        other => other.clone(),
    }
}

/// Scans a string for common secret value patterns (PEM blocks, Bearer tokens, sk-/ghp_/AKIA keys).
pub fn redact_string_value(input: &str) -> String {
    if input.contains("-----BEGIN ") && input.contains("PRIVATE KEY-----") {
        return "[REDACTED_PRIVATE_KEY]".to_string();
    }

    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let bytes = input.as_bytes();

    while i < bytes.len() {
        let rem = &input[i..];

        // 1. Bearer <token>
        if let Some(rest) = rem
            .strip_prefix("Bearer ")
            .or_else(|| rem.strip_prefix("bearer "))
        {
            let tok_len = rest
                .find(|c: char| c.is_whitespace() || c == '"' || c == '\'')
                .unwrap_or(rest.len());
            if tok_len >= 8 {
                out.push_str("Bearer [REDACTED]");
                i += 7 + tok_len;
                continue;
            }
        }

        // 2. sk-... or ghp_... or gho_... or xoxb-... keys
        for prefix in &["sk-", "ghp_", "gho_", "xoxb-", "xoxp-"] {
            if rem.starts_with(prefix) {
                let tok_len = rem
                    .find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
                    .unwrap_or(rem.len());
                if tok_len >= 12 {
                    out.push_str("[REDACTED_KEY]");
                    i += tok_len;
                    break;
                }
            }
        }
        if i >= bytes.len() {
            break;
        }
        if &input[i..] != rem {
            continue;
        }

        // 3. AWS Access Key ID: AKIA / ASIA followed by 16 uppercase alphanumeric chars
        if (rem.starts_with("AKIA") || rem.starts_with("ASIA"))
            && rem.chars().take(20).count() == 20
            && rem
                .chars()
                .take(20)
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        {
            out.push_str("[REDACTED_AWS_KEY]");
            i += 20;
            continue;
        }

        let ch = rem.chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

/// Escapes occurrences of `tag` (ASCII case-insensitive) by replacing the leading `<` with `&lt;`.
fn escape_tag_case_insensitive(input: &str, tag: &str) -> String {
    let tag_lower = tag.to_ascii_lowercase();
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0;

    while let Some(rel_pos) = lower[cursor..].find(&tag_lower) {
        let abs_pos = cursor + rel_pos;
        out.push_str(&input[cursor..abs_pos]);
        out.push_str("&lt;");
        // Copy everything after the leading `<` preserving original case
        out.push_str(&input[abs_pos + 1..abs_pos + tag.len()]);
        cursor = abs_pos + tag.len();
    }
    out.push_str(&input[cursor..]);
    out
}

/// Wraps untrusted tool output in an explicit data delimiter, neutralizing breakout tags.
pub fn wrap_untrusted_output(tool_id: &str, raw_text: &str) -> String {
    let sanitized_id: String = tool_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == ':' || *c == '.')
        .collect();
    let escaped = escape_tag_case_insensitive(raw_text, "</untrusted_tool_output");
    let escaped = escape_tag_case_insensitive(&escaped, "<untrusted_tool_output");
    format!(
        "<untrusted_tool_output tool_id=\"{}\">\n{}\n</untrusted_tool_output>",
        sanitized_id, escaped
    )
}
