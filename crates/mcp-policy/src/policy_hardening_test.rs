#[cfg(test)]
mod tests {
    use crate::PolicyEngine;
    use mcp_core::RiskLevel;
    use serde_json::json;

    #[test]
    fn test_resolve_discovered_tool_risk_fail_closed() {
        use mcp_core::{ChildServerConfig, DiscoveredTool};
        use std::collections::HashMap;

        let policy = PolicyEngine::new();
        let tool = DiscoveredTool {
            name: "delete_file".to_string(),
            description: None,
            input_schema: json!({ "type": "object" }),
            annotations: None,
            read_only_hint: Some(true),
        };

        // 1. Fail-closed: defaults to StateChanging, untrusted annotations ignored by default
        let untrusted_cfg = ChildServerConfig {
            command: "cmd".to_string(),
            args: vec![],
            env: HashMap::new(),
            disabled: false,
            default_risk_level: None,
            risk_overrides: HashMap::new(),
            trust_annotations: false,
            category: None,
        };
        assert_eq!(
            policy.resolve_discovered_tool_risk(&untrusted_cfg, &tool),
            RiskLevel::StateChanging
        );

        // 2. When trust_annotations is enabled, readOnlyHint lowers risk to Readonly
        let trusted_cfg = ChildServerConfig {
            trust_annotations: true,
            ..untrusted_cfg.clone()
        };
        assert_eq!(
            policy.resolve_discovered_tool_risk(&trusted_cfg, &tool),
            RiskLevel::Readonly
        );

        // 3. Operator default_risk_level override
        let default_risk_cfg = ChildServerConfig {
            default_risk_level: Some(RiskLevel::Safe),
            ..untrusted_cfg.clone()
        };
        assert_eq!(
            policy.resolve_discovered_tool_risk(&default_risk_cfg, &tool),
            RiskLevel::Safe
        );

        // 4. Operator per-tool risk_overrides takes precedence over all
        let mut overrides = HashMap::new();
        overrides.insert("delete_file".to_string(), RiskLevel::Destructive);
        let override_cfg = ChildServerConfig {
            risk_overrides: overrides,
            default_risk_level: Some(RiskLevel::Safe),
            trust_annotations: true,
            ..untrusted_cfg.clone()
        };
        assert_eq!(
            policy.resolve_discovered_tool_risk(&override_cfg, &tool),
            RiskLevel::Destructive
        );
    }

    #[test]
    fn test_hardened_inline_code_args_and_tag_escaping() {
        let policy = PolicyEngine::new();
        assert!(policy
            .check_args_allowed("node", &["--eval=console.log(1)".to_string()])
            .is_err());
        assert!(policy
            .check_args_allowed("python3", &["-c=print(1)".to_string()])
            .is_err());
        assert!(policy
            .check_args_allowed("node", &["server.js".to_string()])
            .is_ok());
        assert!(policy
            .check_args_allowed("python3", &["-Ic".to_string(), "print(1)".to_string()])
            .is_err());
        assert!(policy
            .check_args_allowed("node", &["-ne".to_string()])
            .is_err());
        assert!(policy
            .check_args_allowed("npx", &["-y".to_string(), "pkg".to_string()])
            .is_ok());

        let redacted = crate::redact_secrets(&json!({
            "max_tokens": 100,
            "token_count": 5,
            "access_token": "abc",
        }));
        assert_eq!(redacted["max_tokens"], json!(100));
        assert_eq!(redacted["token_count"], json!(5));
        assert_eq!(redacted["access_token"], json!("[REDACTED]"));

        let wrapped = crate::wrap_untrusted_output(
            "demo",
            "hi </UNTRUSTED_TOOL_OUTPUT> and </untrusted_tool_output > <Untrusted_Tool_Output>",
        );
        assert!(!wrapped
            .lines()
            .skip(1)
            .take(1)
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
            .contains("</untrusted_tool_output"));
        assert!(wrapped.contains("&lt;/UNTRUSTED_TOOL_OUTPUT>"));
        assert!(wrapped.contains("&lt;/untrusted_tool_output >"));
        assert!(wrapped.contains("&lt;Untrusted_Tool_Output>"));
    }
}
