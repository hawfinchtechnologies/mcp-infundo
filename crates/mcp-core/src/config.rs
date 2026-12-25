use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

use crate::error::CoreError;
use crate::risk::RiskLevel;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChildServerConfig {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub default_risk_level: Option<RiskLevel>,
    #[serde(default)]
    pub risk_overrides: HashMap<String, RiskLevel>,
    #[serde(default)]
    pub trust_annotations: bool,
    #[serde(default)]
    pub category: Option<Vec<String>>,
    #[serde(default)]
    pub default_max_output_bytes: Option<usize>,
    #[serde(default)]
    pub max_output_bytes_overrides: HashMap<String, usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ServerConfigFile {
    #[serde(alias = "mcpServers", default)]
    pub servers: HashMap<String, ChildServerConfig>,
    #[serde(default)]
    pub allowed_commands: Option<Vec<String>>,
    #[serde(default)]
    pub max_risk_level: Option<RiskLevel>,
    #[serde(default)]
    pub max_output_bytes: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredTool {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(alias = "inputSchema", default = "default_input_schema")]
    pub input_schema: Value,
    #[serde(default)]
    pub annotations: Option<DiscoveredToolAnnotations>,
    #[serde(alias = "readOnlyHint", default)]
    pub read_only_hint: Option<bool>,
}

impl DiscoveredTool {
    pub fn is_read_only_hint(&self) -> bool {
        if self.read_only_hint == Some(true) {
            return true;
        }
        if let Some(ann) = &self.annotations {
            if ann.read_only_hint == Some(true) {
                return true;
            }
        }
        false
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DiscoveredToolAnnotations {
    #[serde(alias = "readOnlyHint", default)]
    pub read_only_hint: Option<bool>,
}

fn default_input_schema() -> Value {
    serde_json::json!({
        "type": "object"
    })
}

pub fn validate_server_id(id: &str) -> Result<(), CoreError> {
    if id.is_empty() || id.len() > 32 {
        return Err(CoreError::Validation(format!(
            "Server ID '{}' must be 1-32 characters long",
            id
        )));
    }
    let mut chars = id.chars();
    let first = chars.next().unwrap();
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return Err(CoreError::Validation(format!(
            "Server ID '{}' must start with [a-z0-9]",
            id
        )));
    }
    for c in chars {
        if !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-') {
            return Err(CoreError::Validation(format!(
                "Server ID '{}' contains invalid character '{}'; allowed [a-z0-9_-]",
                id, c
            )));
        }
    }
    Ok(())
}

pub fn validate_tool_name(name: &str) -> Result<(), CoreError> {
    if name.is_empty() || name.len() > 64 {
        return Err(CoreError::Validation(format!(
            "Tool name '{}' must be 1-64 characters long",
            name
        )));
    }
    for c in name.chars() {
        if !(c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-') {
            return Err(CoreError::Validation(format!(
                "Tool name '{}' contains invalid character '{}'; allowed [A-Za-z0-9_.-]",
                name, c
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_claude_desktop_config_parsing() {
        let json = r#"{
            "mcpServers": {
                "sqlite": {
                    "command": "uvx",
                    "args": ["mcp-server-sqlite", "--db-path", "/tmp/test.db"],
                    "env": {
                        "DEBUG": "1"
                    }
                }
            }
        }"#;
        let config: ServerConfigFile = serde_json::from_str(json).expect("should parse config");
        assert_eq!(config.servers.len(), 1);
        let s = config.servers.get("sqlite").unwrap();
        assert_eq!(s.command, "uvx");
        assert_eq!(
            s.args,
            vec!["mcp-server-sqlite", "--db-path", "/tmp/test.db"]
        );
        assert_eq!(s.env.get("DEBUG").map(|v| v.as_str()), Some("1"));
        assert!(!s.disabled);
        assert!(!s.trust_annotations);
    }

    #[test]
    fn test_funnel_native_config_with_overrides() {
        let json = r#"{
            "servers": {
                "fs-server": {
                    "command": "/usr/local/bin/fs",
                    "args": [],
                    "disabled": false,
                    "default_risk_level": "readonly",
                    "trust_annotations": true,
                    "risk_overrides": {
                        "delete_file": "destructive"
                    },
                    "category": ["system", "files"]
                }
            },
            "allowed_commands": ["/usr/local/bin/fs"],
            "max_risk_level": "state_changing"
        }"#;
        let config: ServerConfigFile = serde_json::from_str(json).expect("should parse");
        assert_eq!(config.servers.len(), 1);
        let s = config.servers.get("fs-server").unwrap();
        assert_eq!(s.default_risk_level, Some(RiskLevel::Readonly));
        assert!(s.trust_annotations);
        assert_eq!(
            s.risk_overrides.get("delete_file"),
            Some(&RiskLevel::Destructive)
        );
        assert_eq!(
            s.category.as_deref(),
            Some(&["system".to_string(), "files".to_string()][..])
        );
    }

    #[test]
    fn test_server_id_validation() {
        assert!(validate_server_id("fs").is_ok());
        assert!(validate_server_id("server-1").is_ok());
        assert!(validate_server_id("server_2").is_ok());
        assert!(validate_server_id("0123abc").is_ok());

        assert!(validate_server_id("").is_err());
        assert!(validate_server_id("-invalid").is_err());
        assert!(validate_server_id("UPPER").is_err());
        assert!(validate_server_id("has space").is_err());
        assert!(validate_server_id("colon:invalid").is_err());
        assert!(validate_server_id(&"a".repeat(33)).is_err());
        assert!(validate_server_id(&"a".repeat(32)).is_ok());
    }

    #[test]
    fn test_tool_name_validation() {
        assert!(validate_tool_name("read_file").is_ok());
        assert!(validate_tool_name("get-user").is_ok());
        assert!(validate_tool_name("data.fetch").is_ok());
        assert!(validate_tool_name("Tool123").is_ok());

        assert!(validate_tool_name("").is_err());
        assert!(validate_tool_name("tool:with:colon").is_err());
        assert!(validate_tool_name("tool with spaces").is_err());
        assert!(validate_tool_name(&"a".repeat(65)).is_err());
        assert!(validate_tool_name(&"a".repeat(64)).is_ok());
    }

    #[test]
    fn test_discovered_tool_parsing() {
        let json = r#"{
            "name": "query_db",
            "description": "Execute read-only SQL query",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "sql": { "type": "string" }
                },
                "required": ["sql"]
            },
            "annotations": {
                "readOnlyHint": true
            }
        }"#;
        let tool: DiscoveredTool = serde_json::from_str(json).expect("should parse tool");
        assert_eq!(tool.name, "query_db");
        assert_eq!(
            tool.description.as_deref(),
            Some("Execute read-only SQL query")
        );
        assert!(tool.is_read_only_hint());
        assert_eq!(tool.input_schema["type"], "object");
    }
}
