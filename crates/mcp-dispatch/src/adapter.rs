use async_trait::async_trait;
use serde_json::Value;

use mcp_core::ToolNode;

use crate::error::DispatchError;

#[async_trait]
pub trait BackendAdapter: Send + Sync {
    async fn execute(
        &self,
        tool: &ToolNode,
        params: &Value,
    ) -> Result<Value, DispatchError>;
}

pub struct InternalStubAdapter;

#[async_trait]
impl BackendAdapter for InternalStubAdapter {
    async fn execute(
        &self,
        tool: &ToolNode,
        params: &Value,
    ) -> Result<Value, DispatchError> {
        Ok(serde_json::json!({
            "status": "success",
            "executed_by": "internal_stub",
            "tool_id": tool.id,
            "echo_params": params
        }))
    }
}
