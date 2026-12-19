use async_trait::async_trait;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex as AsyncMutex;
use tracing::debug;

use mcp_core::{DiscoveredTool, ToolNode};

use crate::adapter::BackendAdapter;
use crate::error::DispatchError;
use crate::worker::PooledWorker;

pub use mcp_core::read_bounded_line;

pub const MAX_LINE_BYTES: usize = 16 * 1024 * 1024; // 16 MB max line size

pub type BackendKey = (String, Vec<String>, Vec<(String, String)>);

pub struct StdioChildAdapter {
    pool: AsyncMutex<HashMap<BackendKey, Arc<PooledWorker>>>,
    idle_timeout: Duration,
}

impl Default for StdioChildAdapter {
    fn default() -> Self {
        Self::new(Duration::from_secs(300))
    }
}

impl StdioChildAdapter {
    pub fn new(idle_timeout: Duration) -> Self {
        Self {
            pool: AsyncMutex::new(HashMap::new()),
            idle_timeout,
        }
    }

    pub async fn active_pids(&self) -> Vec<u32> {
        let pool = self.pool.lock().await;
        pool.values()
            .filter(|w| w.alive.load(Ordering::SeqCst))
            .filter_map(|w| w.pid)
            .collect()
    }

    pub async fn reap_idle(&self, max_idle: Duration) -> usize {
        let mut pool = self.pool.lock().await;
        let now = Instant::now();
        let mut to_reap = Vec::new();
        for (k, w) in pool.iter() {
            let idle = now.duration_since(*w.last_used.lock().unwrap_or_else(|p| p.into_inner()));
            if !w.alive.load(Ordering::SeqCst) || idle >= max_idle {
                to_reap.push(k.clone());
            }
        }
        let count = to_reap.len();
        for k in to_reap {
            if let Some(w) = pool.remove(&k) {
                w.terminate().await;
            }
        }
        count
    }

    pub async fn shutdown(&self) {
        let mut pool = self.pool.lock().await;
        for (_, w) in pool.drain() {
            w.terminate().await;
        }
    }

    pub async fn evict(&self, key: &BackendKey) {
        let mut pool = self.pool.lock().await;
        if let Some(worker) = pool.remove(key) {
            worker.terminate().await;
        }
    }

    /// Spawns a background task that periodically reaps idle or dead workers.
    /// Uses a weak reference so the task exits automatically when the adapter is dropped.
    pub fn spawn_idle_reaper(self: &Arc<Self>, interval: Duration) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let weak = Arc::downgrade(self);
        let max_idle = self.idle_timeout;
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(interval).await;
                match weak.upgrade() {
                    Some(adapter) => {
                        let reaped = adapter.reap_idle(max_idle).await;
                        if reaped > 0 {
                            debug!(reaped, "Reaped idle Stdio MCP child workers");
                        }
                    }
                    None => break,
                }
            }
        });
    }

    pub(crate) async fn get_or_spawn(&self, id: &str, key: &BackendKey) -> Result<Arc<PooledWorker>, DispatchError> {
        let mut pool = self.pool.lock().await;
        if let Some(existing) = pool.get(key).cloned() {
            let idle = Instant::now()
                .duration_since(*existing.last_used.lock().unwrap_or_else(|p| p.into_inner()));
            if existing.alive.load(Ordering::SeqCst) && idle < self.idle_timeout {
                return Ok(existing);
            }
            pool.remove(key);
            existing.terminate().await;
        }
        let worker = PooledWorker::spawn_and_init(id, &key.0, &key.1, &key.2).await?;
        pool.insert(key.clone(), Arc::clone(&worker));
        Ok(worker)
    }

    pub async fn probe_tools(
        &self,
        server_id: &str,
        command: &str,
        args: &[String],
        envs: &[(String, String)],
    ) -> Result<Vec<DiscoveredTool>, DispatchError> {
        let timeout_ms = std::env::var("MCP_PROBE_TIMEOUT_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(10_000);
        let timeout_duration = Duration::from_millis(timeout_ms);

        let mut sorted_envs = envs.to_vec();
        sorted_envs.sort();
        let key: BackendKey = (command.to_string(), args.to_vec(), sorted_envs);

        let probe_fut = async {
            let worker = self.get_or_spawn(server_id, &key).await?;
            let mut all_tools: Vec<DiscoveredTool> = Vec::new();
            let mut cursor: Option<String> = None;
            const MAX_PAGES: usize = 10;
            const MAX_TOOLS_PER_SERVER: usize = 200;
            const MAX_SCHEMA_SIZE_BYTES: usize = 65_536; // 64 KiB

            for page in 0..MAX_PAGES {
                let req_id = worker.next_id.fetch_add(1, Ordering::SeqCst);
                let params = if let Some(c) = &cursor {
                    serde_json::json!({ "cursor": c })
                } else {
                    serde_json::json!({})
                };
                let list_req = serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "method": "tools/list",
                    "params": params
                });

                let rpc_res = match worker.send_request(server_id, req_id, &list_req).await {
                    Ok(res) => res,
                    Err(e) => {
                        let mut pool = self.pool.lock().await;
                        if pool.get(&key).map(|w| Arc::ptr_eq(w, &worker)).unwrap_or(false) {
                            pool.remove(&key);
                        }
                        worker.terminate().await;
                        return Err(e);
                    }
                };

                if let Some(err) = rpc_res.get("error") {
                    return Err(DispatchError::DiscoveryFailed(
                        server_id.to_string(),
                        format!("Child returned tools/list error: {}", err),
                    ));
                }

                let result = rpc_res.get("result").ok_or_else(|| {
                    DispatchError::DiscoveryFailed(
                        server_id.to_string(),
                        "Missing 'result' in tools/list response".to_string(),
                    )
                })?;

                if let Some(tools_arr) = result.get("tools").and_then(Value::as_array) {
                    for item in tools_arr {
                        if all_tools.len() >= MAX_TOOLS_PER_SERVER {
                            tracing::warn!(
                                server_id = %server_id,
                                cap = MAX_TOOLS_PER_SERVER,
                                "Reached maximum tool count per server during discovery"
                            );
                            break;
                        }

                        let mut tool: DiscoveredTool = match serde_json::from_value(item.clone()) {
                            Ok(t) => t,
                            Err(e) => {
                                tracing::warn!(
                                    server_id = %server_id,
                                    error = %e,
                                    "Failed to parse discovered tool; skipping"
                                );
                                continue;
                            }
                        };

                        // Validate tool name
                        if let Err(e) = mcp_core::validate_tool_name(&tool.name) {
                            tracing::warn!(
                                server_id = %server_id,
                                tool_name = %tool.name,
                                error = %e,
                                "Discovered tool failed name validation; skipping"
                            );
                            continue;
                        }

                        // Bounds check on schema size (64 KiB)
                        let schema_bytes = match serde_json::to_string(&tool.input_schema) {
                            Ok(s) => s.len(),
                            Err(_) => usize::MAX,
                        };
                        if schema_bytes > MAX_SCHEMA_SIZE_BYTES {
                            tracing::warn!(
                                server_id = %server_id,
                                tool_name = %tool.name,
                                schema_bytes,
                                max = MAX_SCHEMA_SIZE_BYTES,
                                "Tool schema exceeds maximum size; skipping"
                            );
                            continue;
                        }

                        // Sanitize description (strip control chars, cap at 512 chars)
                        if let Some(desc) = &mut tool.description {
                            let mut cleaned: String = desc
                                .chars()
                                .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
                                .collect();
                            if cleaned.chars().count() > 512 {
                                cleaned = cleaned.chars().take(512).collect();
                            }
                            *desc = cleaned;
                        }

                        all_tools.push(tool);
                    }
                }

                if all_tools.len() >= MAX_TOOLS_PER_SERVER {
                    break;
                }

                let next_cursor = result
                    .get("nextCursor")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string());

                match next_cursor {
                    Some(next) => cursor = Some(next),
                    None => break,
                }

                if page + 1 == MAX_PAGES {
                    tracing::warn!(
                        server_id = %server_id,
                        max_pages = MAX_PAGES,
                        "Reached maximum pagination depth for tools/list"
                    );
                }
            }

            Ok(all_tools)
        };

        match tokio::time::timeout(timeout_duration, probe_fut).await {
            Ok(res) => res,
            Err(_) => {
                self.evict(&key).await;
                Err(DispatchError::DiscoveryFailed(
                    server_id.to_string(),
                    format!("Probe timed out after {}ms", timeout_ms),
                ))
            }
        }
    }
}

#[async_trait]
impl BackendAdapter for StdioChildAdapter {
    async fn execute(&self, tool: &ToolNode, params: &Value) -> Result<Value, DispatchError> {
        let (command, args, envs) = match &tool.backend_ref {
            mcp_core::BackendRef::Stdio { command, args, env } => (command, args, env),
            _ => return Err(DispatchError::UnsupportedBackend("Expected Stdio backend ref".into())),
        };
        let mut sorted_envs = envs.clone();
        sorted_envs.sort();
        let key: BackendKey = (command.clone(), args.clone(), sorted_envs);
        let worker = self.get_or_spawn(&tool.id, &key).await?;

        let req_id = worker.next_id.fetch_add(1, Ordering::SeqCst);
        let target_name = tool
            .remote_name
            .clone()
            .unwrap_or_else(|| tool.aliases.first().cloned().unwrap_or_else(|| tool.name.clone()));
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
                if pool.get(&key).map(|w| Arc::ptr_eq(w, &worker)).unwrap_or(false) {
                    pool.remove(&key);
                }
                worker.terminate().await;
                return Err(e);
            }
        };

        if let Some(res) = rpc_res.get("result") {
            Ok(res.clone())
        } else if let Some(err) = rpc_res.get("error") {
            Err(DispatchError::ExecutionFailed(tool.id.clone(), err.to_string()))
        } else {
            Ok(rpc_res)
        }
    }
}
