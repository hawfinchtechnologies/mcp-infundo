use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use tracing::warn;

use mcp_core::{RiskLevel, ServerConfigFile, ToolNode};

use crate::budget::{parse_max_output_bytes, truncate_json};
use crate::command::{resolve_allowlist, resolve_executable};
use crate::error::PolicyError;
use crate::rate_limit::RateLimiter;
use crate::redact::redact_secrets;
use crate::validator::validate_params;

#[derive(Debug, Clone, Default)]
pub struct ConfigPolicyOverrides {
    pub allowed_commands: Option<HashSet<String>>,
    pub max_risk_level: Option<RiskLevel>,
    pub max_output_bytes: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct PolicyEngine {
    pub max_risk_level: RiskLevel,
    pub allowlist: Option<HashSet<String>>,
    pub denylist: HashSet<String>,
    pub max_output_bytes: usize,
    pub allowed_commands: Option<HashSet<String>>,
    pub blocked_commands: HashSet<String>,
    pub rate_limiter: RateLimiter,
    pub config_overrides: Arc<Mutex<ConfigPolicyOverrides>>,
}

impl Default for PolicyEngine {
    fn default() -> Self {
        let max_risk = match std::env::var("MCP_MAX_RISK_LEVEL")
            .unwrap_or_default()
            .to_lowercase()
            .as_str()
        {
            "safe" => RiskLevel::Safe,
            "state_changing" => RiskLevel::StateChanging,
            "destructive" => RiskLevel::Destructive,
            "critical" => RiskLevel::Critical,
            _ => RiskLevel::Readonly,
        };

        let blocked_commands: HashSet<String> = [
            "sh",
            "bash",
            "zsh",
            "dash",
            "ksh",
            "csh",
            "cmd",
            "powershell",
            "pwsh",
            "busybox",
            "env",
            "xargs",
            "nohup",
            "sudo",
            "su",
            "doas",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        let allowed_commands = std::env::var("MCP_ALLOWED_COMMANDS")
            .ok()
            .map(|var| resolve_allowlist(var.split(',')));

        Self {
            max_risk_level: max_risk,
            allowlist: None,
            denylist: HashSet::new(),
            max_output_bytes: parse_max_output_bytes(
                std::env::var("MCP_MAX_OUTPUT_BYTES").ok().as_deref(),
            ),
            allowed_commands,
            blocked_commands,
            rate_limiter: RateLimiter::default(),
            config_overrides: Arc::new(Mutex::new(ConfigPolicyOverrides::default())),
        }
    }
}

impl PolicyEngine {
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies `allowed_commands` and `max_risk_level` from a verified `ServerConfigFile`.
    pub fn apply_server_config(&self, config: &ServerConfigFile) {
        let mut guard = self
            .config_overrides
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        guard.allowed_commands = config
            .allowed_commands
            .as_ref()
            .map(|cmds| resolve_allowlist(cmds.iter()));
        guard.max_risk_level = config.max_risk_level;
        guard.max_output_bytes = config.max_output_bytes.filter(|&n| n > 0);
    }

    /// Returns true if an allowlist is configured via `allowed_commands` or `ServerConfigFile`.
    pub fn has_allowed_commands(&self) -> bool {
        if self.allowed_commands.is_some() {
            return true;
        }
        self.config_overrides
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .allowed_commands
            .is_some()
    }

    pub fn effective_max_risk_level(&self) -> RiskLevel {
        self.config_overrides
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .max_risk_level
            .unwrap_or(self.max_risk_level)
    }

    pub fn check_tool_allowed(&self, tool: &ToolNode) -> Result<(), PolicyError> {
        if self.denylist.contains(&tool.id) {
            warn!(tool_id = %tool.id, "Tool is explicitly blacklisted");
            return Err(PolicyError::Blocked(
                tool.id.clone(),
                "Explicitly blacklisted by policy".to_string(),
            ));
        }

        if let Some(ref allowlist) = self.allowlist {
            if !allowlist.contains(&tool.id) {
                warn!(tool_id = %tool.id, "Tool is not in active allowlist");
                return Err(PolicyError::Blocked(
                    tool.id.clone(),
                    "Not included in active allowlist".to_string(),
                ));
            }
        }

        let max_risk = self.effective_max_risk_level();
        if tool.risk_level > max_risk {
            warn!(
                tool_id = %tool.id,
                tool_risk = ?tool.risk_level,
                max_risk = ?max_risk,
                "Tool risk level exceeds maximum policy threshold"
            );
            return Err(PolicyError::RiskExceeded(tool.risk_level, max_risk));
        }

        self.rate_limiter.check_and_consume(&tool.id)?;
        Ok(())
    }

    /// Builds a command allowlist; entries are resolved to canonical absolute paths.
    pub fn with_allowed_commands<I, S>(mut self, commands: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.allowed_commands = Some(resolve_allowlist(commands));
        self
    }

    pub fn check_command_allowed(&self, command: &str) -> Result<(), PolicyError> {
        let blocked = |why: String| PolicyError::CommandBlocked(command.to_string(), why);
        let trimmed = command.trim();
        if trimmed.is_empty() {
            return Err(blocked("Command executable path is empty".into()));
        }

        let cfg_allowed = self
            .config_overrides
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .allowed_commands
            .clone();

        if self.allowed_commands.is_none() && cfg_allowed.is_none() {
            return Err(blocked(
                "No command allowlist configured; set MCP_ALLOWED_COMMANDS or allowed_commands in config (default-deny)".into(),
            ));
        }

        let resolved = resolve_executable(trimmed)
            .ok_or_else(|| blocked("Executable could not be resolved".into()))?;
        let resolved_str = resolved.to_string_lossy().to_string();

        let binary_name = resolved.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let binary_stem = resolved.file_stem().and_then(|n| n.to_str()).unwrap_or("");
        if self.blocked_commands.contains(binary_name)
            || self.blocked_commands.contains(binary_stem)
        {
            return Err(blocked(format!(
                "Execution of '{}' is prohibited by security policy",
                binary_name
            )));
        }

        let in_base = self
            .allowed_commands
            .as_ref()
            .map(|set| set.contains(&resolved_str))
            .unwrap_or(false);
        let in_cfg = cfg_allowed
            .as_ref()
            .map(|set| set.contains(&resolved_str))
            .unwrap_or(false);

        if !in_base && !in_cfg {
            return Err(blocked(format!(
                "'{}' is not in the allowed commands list",
                resolved_str
            )));
        }
        Ok(())
    }

    /// Rejects arguments that turn an allowed interpreter into an arbitrary-code runner.
    pub fn check_args_allowed(&self, command: &str, args: &[String]) -> Result<(), PolicyError> {
        const INLINE_CODE_FLAGS: &[&str] = &["-c", "-e", "-p", "--eval", "--print", "--exec", "-E"];
        if let Some(flag) = args.iter().find(|a| {
            let arg = a.trim();
            // Combined short-flag clusters such as `-ec` or `-Ic` (single dash, 2-4 letters).
            let is_short_cluster = arg.len() >= 3
                && arg.len() <= 5
                && arg.starts_with('-')
                && !arg.starts_with("--")
                && arg[1..].chars().all(|c| c.is_ascii_alphabetic())
                && arg[1..].chars().any(|c| matches!(c, 'c' | 'e' | 'E' | 'p'));
            is_short_cluster
                || INLINE_CODE_FLAGS.iter().any(|&f| {
                    arg == f
                        || arg
                            .strip_prefix(f)
                            .is_some_and(|rest| rest.starts_with('='))
                })
        }) {
            return Err(PolicyError::CommandBlocked(
                command.to_string(),
                format!("Inline-code argument '{}' is not permitted", flag),
            ));
        }
        Ok(())
    }

    pub fn validate_execution(
        &self,
        tool: &ToolNode,
        params: &serde_json::Value,
    ) -> Result<(), PolicyError> {
        self.check_tool_allowed(tool)?;

        if let mcp_core::BackendRef::Stdio { command, args, .. } = &tool.backend_ref {
            self.check_command_allowed(command)?;
            self.check_args_allowed(command, args)?;
        }

        validate_params(&tool.input_schema, params)
    }

    /// Validates child server configuration before spawning or probing.
    pub fn validate_server_config(
        &self,
        server_id: &str,
        config: &mcp_core::ChildServerConfig,
    ) -> Result<(), PolicyError> {
        mcp_core::validate_server_id(server_id)
            .map_err(|e| PolicyError::Blocked(server_id.to_string(), e.to_string()))?;

        self.check_command_allowed(&config.command)?;
        self.check_args_allowed(&config.command, &config.args)?;
        Ok(())
    }

    /// Resolves the risk level for a discovered tool.
    /// In accordance with zero-trust fail-closed policy, defaults to `StateChanging`.
    pub fn resolve_discovered_tool_risk(
        &self,
        config: &mcp_core::ChildServerConfig,
        tool: &mcp_core::DiscoveredTool,
    ) -> RiskLevel {
        if let Some(risk) = config.risk_overrides.get(&tool.name) {
            return *risk;
        }
        if config.trust_annotations && tool.is_read_only_hint() {
            return RiskLevel::Readonly;
        }
        if let Some(default_risk) = config.default_risk_level {
            return default_risk;
        }
        RiskLevel::StateChanging
    }

    pub fn effective_max_output_bytes(&self, tool_override: Option<usize>) -> usize {
        if let Some(n) = tool_override.filter(|&n| n > 0) {
            return n;
        }
        self.config_overrides
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .max_output_bytes
            .unwrap_or(self.max_output_bytes)
    }

    pub fn shape_output(&self, value: &serde_json::Value) -> (serde_json::Value, bool) {
        self.shape_output_with_limit(value, self.effective_max_output_bytes(None))
    }

    pub fn shape_output_for_tool(
        &self,
        tool: &ToolNode,
        value: &serde_json::Value,
    ) -> (serde_json::Value, bool) {
        self.shape_output_with_limit(
            value,
            self.effective_max_output_bytes(tool.max_output_bytes),
        )
    }

    fn shape_output_with_limit(
        &self,
        value: &serde_json::Value,
        max_bytes: usize,
    ) -> (serde_json::Value, bool) {
        let redacted = redact_secrets(value);
        truncate_json(&redacted, max_bytes)
    }
}
