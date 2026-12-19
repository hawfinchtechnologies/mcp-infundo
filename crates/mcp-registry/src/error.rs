use thiserror::Error;

#[derive(Error, Debug)]
pub enum RegistryError {
    #[error("Core error: {0}")]
    Core(#[from] mcp_core::CoreError),

    #[error("Tool not found: {0}")]
    NotFound(String),

    #[error("Duplicate tool registered: {0}")]
    Duplicate(String),

    #[error("Schema hash mismatch for tool {0}: expected {1}, calculated {2}")]
    HashMismatch(String, String, String),

    #[error("Missing pinned schema_hash for tool {0}")]
    MissingSchemaHash(String),

    #[error("Insecure manifest permissions on '{0}': {1}")]
    InsecurePermissions(String, String),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Parse error: {0}")]
    Parse(String),
}
