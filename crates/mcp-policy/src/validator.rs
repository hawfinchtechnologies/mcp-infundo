use serde_json::Value;
use tracing::warn;

use crate::error::PolicyError;

pub fn validate_params(schema: &Value, params: &Value) -> Result<(), PolicyError> {
    match jsonschema::validator_for(schema) {
        Ok(validator) => {
            let mut errors = Vec::new();
            for error in validator.iter_errors(params) {
                let path_str = error.instance_path().to_string();
                let field_label = if path_str.is_empty() {
                    "<root>".to_string()
                } else {
                    path_str.trim_start_matches('/').to_string()
                };
                let expected_type = schema
                    .get("properties")
                    .and_then(|p| p.get(&field_label))
                    .and_then(|f| f.get("type"))
                    .and_then(Value::as_str)
                    .map(|t| format!(" (expected type: {})", t))
                    .unwrap_or_default();
                errors.push(format!(
                    "field '{}': {}{}",
                    field_label, error, expected_type
                ));
            }
            if !errors.is_empty() {
                let required_hint = schema
                    .get("required")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        let reqs: Vec<&str> = arr.iter().filter_map(Value::as_str).collect();
                        format!(" [required fields: {}]", reqs.join(", "))
                    })
                    .unwrap_or_default();
                let err_msg = format!("{}{}", errors.join("; "), required_hint);
                warn!(error = %err_msg, "Parameter validation failed");
                return Err(PolicyError::SchemaValidation(
                    "parameters".to_string(),
                    err_msg,
                ));
            }
            Ok(())
        }
        Err(e) => {
            warn!(error = %e, "Invalid JSON Schema definition");
            Err(PolicyError::SchemaValidation(
                "schema".to_string(),
                e.to_string(),
            ))
        }
    }
}
