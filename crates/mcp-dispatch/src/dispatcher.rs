use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;
use tokio::time::timeout;
use tracing::{error, info, warn};

use mcp_core::{BackendRef, ExecutionResult, RiskLevel, ToolNode};
use mcp_policy::PolicyEngine;

use crate::adapter::{BackendAdapter, InternalStubAdapter};
use crate::breaker::CircuitBreaker;
use crate::error::DispatchError;
use crate::stdio_child::StdioChildAdapter;

pub struct Dispatcher {
    policy: PolicyEngine,
    stub_adapter: Arc<dyn BackendAdapter>,
    stdio_adapter: Arc<StdioChildAdapter>,
    custom_stdio_adapter: Option<Arc<dyn BackendAdapter>>,
    timeout_duration: Duration,
    exec_slots: Arc<Semaphore>,
    breaker: CircuitBreaker,
    max_idempotent_retries: usize,
}

fn max_concurrency() -> usize {
    std::env::var("MCP_MAX_CONCURRENCY")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(8)
}

impl Default for Dispatcher {
    fn default() -> Self {
        Self::new(PolicyEngine::default())
    }
}

impl Dispatcher {
    pub fn new(policy: PolicyEngine) -> Self {
        let stdio_adapter = Arc::new(StdioChildAdapter::default());
        stdio_adapter.spawn_idle_reaper(Duration::from_secs(60));
        Self {
            policy,
            stub_adapter: Arc::new(InternalStubAdapter),
            stdio_adapter,
            custom_stdio_adapter: None,
            timeout_duration: Duration::from_secs(30),
            exec_slots: Arc::new(Semaphore::new(max_concurrency())),
            breaker: CircuitBreaker::default(),
            max_idempotent_retries: 2,
        }
    }

    pub fn with_timeout(mut self, timeout_duration: Duration) -> Self {
        self.timeout_duration = timeout_duration;
        self
    }

    pub fn with_max_concurrency(mut self, n: usize) -> Self {
        self.exec_slots = Arc::new(Semaphore::new(n.max(1)));
        self
    }

    pub fn with_breaker(mut self, breaker: CircuitBreaker) -> Self {
        self.breaker = breaker;
        self
    }

    pub fn with_stdio_adapter(mut self, adapter: Arc<dyn BackendAdapter>) -> Self {
        self.custom_stdio_adapter = Some(adapter);
        self
    }

    pub fn stdio_pool(&self) -> &Arc<StdioChildAdapter> {
        &self.stdio_adapter
    }

    pub fn policy(&self) -> &PolicyEngine {
        &self.policy
    }

    pub async fn probe_server(
        &self,
        server_id: &str,
        config: &mcp_core::ChildServerConfig,
    ) -> Result<Vec<mcp_core::DiscoveredTool>, DispatchError> {
        self.policy.validate_server_config(server_id, config)?;

        let mut env_vec: Vec<(String, String)> = config
            .env
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        env_vec.sort();

        self.stdio_adapter
            .probe_tools(server_id, &config.command, &config.args, &env_vec)
            .await
    }

    pub async fn evict_server(&self, config: &mcp_core::ChildServerConfig) {
        let mut env_vec: Vec<(String, String)> = config
            .env
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        env_vec.sort();
        let key = (config.command.clone(), config.args.clone(), env_vec);
        self.stdio_adapter.evict(&key).await;
    }

    pub async fn shutdown(&self) {
        self.stdio_adapter.shutdown().await;
    }

    fn backend_key(tool: &ToolNode) -> String {
        match &tool.backend_ref {
            BackendRef::InternalStub => "internal_stub".to_string(),
            BackendRef::Stdio { command, args, .. } => {
                format!("stdio:{}:{}", command, args.join(" "))
            }
            other => format!("{:?}", other),
        }
    }

    pub async fn dispatch(
        &self,
        tool: &ToolNode,
        params: &Value,
    ) -> Result<ExecutionResult, DispatchError> {
        let start = Instant::now();
        if let Err(e) = self.policy.validate_execution(tool, params) {
            info!(
                target: "mcp_audit",
                tool_id = %tool.id,
                risk = ?tool.risk_level,
                decision = "denied",
                duration_ms = start.elapsed().as_secs_f64() * 1000.0,
                outcome = "policy_blocked"
            );
            return Err(DispatchError::Policy(e));
        }

        let bkey = Self::backend_key(tool);
        self.breaker.check_allowed(&bkey)?;

        let adapter: Arc<dyn BackendAdapter> = match &tool.backend_ref {
            BackendRef::InternalStub => self.stub_adapter.clone(),
            BackendRef::Stdio { .. } => self
                .custom_stdio_adapter
                .clone()
                .unwrap_or_else(|| self.stdio_adapter.clone()),
            other => {
                return Err(DispatchError::UnsupportedBackend(format!("{:?}", other)));
            }
        };

        let is_idempotent = matches!(tool.risk_level, RiskLevel::Safe | RiskLevel::Readonly);
        let max_attempts = if is_idempotent {
            1 + self.max_idempotent_retries
        } else {
            1
        };

        let mut last_err = None;
        let mut raw_result = None;

        for attempt in 1..=max_attempts {
            let adapter_ref = adapter.clone();
            let slots = self.exec_slots.clone();
            let exec_future = async move {
                let _permit = slots.acquire_owned().await.map_err(|_| {
                    DispatchError::ExecutionFailed(tool.id.clone(), "Dispatcher shut down".into())
                })?;
                adapter_ref.execute(tool, params).await
            };

            match timeout(self.timeout_duration, exec_future).await {
                Ok(Ok(val)) => {
                    self.breaker.record_success(&bkey);
                    raw_result = Some(val);
                    break;
                }
                Ok(Err(e)) => {
                    self.breaker.record_failure(&bkey);
                    if attempt < max_attempts {
                        warn!(tool_id = %tool.id, attempt, "Idempotent tool execution failed; retrying");
                        tokio::time::sleep(Duration::from_millis(20 * attempt as u64)).await;
                    }
                    last_err = Some(e);
                }
                Err(_) => {
                    self.breaker.record_failure(&bkey);
                    error!(tool_id = %tool.id, "Execution timed out; evicting hung worker");
                    if let BackendRef::Stdio { command, args, env } = &tool.backend_ref {
                        let mut sorted_env = env.clone();
                        sorted_env.sort();
                        let key = (command.clone(), args.clone(), sorted_env);
                        self.stdio_adapter.evict(&key).await;
                    }
                    last_err = Some(DispatchError::Timeout(
                        tool.id.clone(),
                        self.timeout_duration.as_millis() as u64,
                    ));
                    break;
                }
            }
        }

        let raw = match raw_result {
            Some(r) => r,
            None => {
                let err = last_err.unwrap_or_else(|| {
                    DispatchError::ExecutionFailed(tool.id.clone(), "Unknown dispatch error".into())
                });
                info!(
                    target: "mcp_audit",
                    tool_id = %tool.id,
                    risk = ?tool.risk_level,
                    decision = "allowed",
                    duration_ms = start.elapsed().as_secs_f64() * 1000.0,
                    outcome = "backend_error"
                );
                return Err(err);
            }
        };

        let (shaped_data, truncated) = self.policy.shape_output_for_tool(tool, &raw);
        info!(
            target: "mcp_audit",
            tool_id = %tool.id,
            risk = ?tool.risk_level,
            decision = "allowed",
            duration_ms = start.elapsed().as_secs_f64() * 1000.0,
            truncated = truncated,
            outcome = "success"
        );

        Ok(ExecutionResult {
            tool_id: tool.id.clone(),
            success: true,
            data: shaped_data,
            truncated,
            message: if truncated {
                Some("Output was truncated to protect model context window".into())
            } else {
                None
            },
        })
    }
}
