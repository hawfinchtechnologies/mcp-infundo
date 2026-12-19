use async_trait::async_trait;
use serde_json::Value;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use mcp_core::ToolNode;

use crate::adapter::BackendAdapter;
use crate::error::DispatchError;
use crate::stdio_child::{BackendKey, StdioChildAdapter};

#[async_trait]
impl BackendAdapter for StdioChildAdapter {
    async fn execute(&self, tool: &ToolNode, params: &Value) -> Result<Value, DispatchError> {
        let (command, args, envs) = match &tool.backend_ref {
            mcp_core::BackendRef::Stdio { command, args, env } => (command, args, env),
            _ => {
                return Err(DispatchError::UnsupportedBackend(
                    "Expected Stdio backend ref".into(),
                ))
            }
        };
        let mut sorted_envs = envs.clone();
        sorted_envs.sort();
        let key: BackendKey = (command.clone(), args.clone(), sorted_envs);
        let worker = self.get_or_spawn(&tool.id, &key).await?;

        let req_id = worker.next_id.fetch_add(1, Ordering::SeqCst);
        let target_name = tool.remote_name.clone().unwrap_or_else(|| {
            tool.aliases
                .first()
                .cloned()
                .unwrap_or_else(|| tool.name.clone())
        });
        let call_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "method": "tools/call",
            "params": { "name": target_name, "arguments": params }
        });

        let rpc_res = match worker.send_request(&tool.id, req_id, &call_req).await {
            Ok(res) => res,
            Err(e) => {
                let mut pool = self.pool.lock().await;
                if pool
                    .get(&key)
                    .map(|w| Arc::ptr_eq(w, &worker))
                    .unwrap_or(false)
                {
                    pool.remove(&key);
                }
                worker.terminate().await;
                return Err(e);
            }
        };

        if let Some(res) = rpc_res.get("result") {
            Ok(res.clone())
        } else if let Some(err) = rpc_res.get("error") {
            Err(DispatchError::ExecutionFailed(
                tool.id.clone(),
                err.to_string(),
            ))
        } else {
            Ok(rpc_res)
        }
    }
}
