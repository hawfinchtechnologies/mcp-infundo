use thiserror::Error;

#[derive(Error, Debug)]
pub enum DispatchError {
    #[error("Core error: {0}")]
    Core(#[from] mcp_core::CoreError),

    #[error("Policy error: {0}")]
    Policy(#[from] mcp_policy::PolicyError),

    #[error("Serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("Backend execution failed for '{0}': {1}")]
    ExecutionFailed(String, String),

    #[error("Timeout executing tool '{0}' after {1}ms")]
    Timeout(String, u64),

    #[error("Unsupported backend kind: {0}")]
    UnsupportedBackend(String),

    #[error("Backend circuit breaker is open for '{0}'; service temporarily unavailable")]
    CircuitOpen(String),

    #[error("Discovery failed for server '{0}': {1}")]
    DiscoveryFailed(String, String),
}
