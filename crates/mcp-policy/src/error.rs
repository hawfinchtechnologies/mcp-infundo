use thiserror::Error;

#[derive(Error, Debug)]
pub enum PolicyError {
    #[error("Core error: {0}")]
    Core(#[from] mcp_core::CoreError),

    #[error("Tool '{0}' is blocked by policy: {1}")]
    Blocked(String, String),

    #[error("Risk level '{0:?}' exceeds max allowed risk '{1:?}'")]
    RiskExceeded(mcp_core::RiskLevel, mcp_core::RiskLevel),

    #[error("Parameter schema validation failed for tool '{0}': {1}")]
    SchemaValidation(String, String),

    #[error("Output budget exceeded: size {0} bytes > limit {1} bytes")]
    BudgetExceeded(usize, usize),

    #[error("Command execution blocked for '{0}': {1}")]
    CommandBlocked(String, String),

    #[error("Rate limit exceeded for tool '{0}'")]
    RateLimited(String),
}
