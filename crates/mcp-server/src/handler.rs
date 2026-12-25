use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::error;

use mcp_dispatch::Dispatcher;
use mcp_policy::wrap_untrusted_output;
use mcp_registry::Registry;

use crate::discovery::DiscoveryManager;
use crate::protocol::{JsonRpcRequest, JsonRpcResponse};

pub struct Handler {
    registry: Arc<RwLock<Registry>>,
    dispatcher: Arc<Dispatcher>,
    discovery_manager: Option<Arc<DiscoveryManager>>,
}

impl Handler {
    pub fn new(registry: Arc<RwLock<Registry>>, dispatcher: Arc<Dispatcher>) -> Self {
        Self {
            registry,
            dispatcher,
            discovery_manager: None,
        }
    }

    pub fn with_discovery_manager(mut self, manager: Arc<DiscoveryManager>) -> Self {
        self.discovery_manager = Some(manager);
        self
    }

    pub async fn shutdown(&self) {
        self.dispatcher.shutdown().await;
    }

    pub async fn handle_request(&self, req: JsonRpcRequest) -> JsonRpcResponse {
        match req.method.as_str() {
            "initialize" => self.handle_initialize(req.id).await,
            "notifications/initialized" => JsonRpcResponse::success(req.id, json!({})),
            "ping" => JsonRpcResponse::success(req.id, json!({})),
            "tools/list" => self.handle_tools_list(req.id).await,
            "tools/call" => self.handle_tools_call(req.id, req.params).await,
            other => {
                error!(method = %other, "Unknown JSON-RPC method requested");
                JsonRpcResponse::error(req.id, -32601, format!("Method not found: {}", other))
            }
        }
    }

    async fn handle_initialize(&self, id: Option<Value>) -> JsonRpcResponse {
        JsonRpcResponse::success(
            id,
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": "edge-mcp-proxy",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }),
        )
    }

    async fn handle_tools_list(&self, id: Option<Value>) -> JsonRpcResponse {
        let mut tools = vec![
            json!({
                "name": "search_tool",
                "description": "Fast index/graph search across thousands of edge tools. Call this first to discover capabilities.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "query": {
                            "type": "string",
                            "description": "Keywords or intent describing desired action"
                        },
                        "limit": {
                            "type": "integer",
                            "description": "Maximum number of tools to retrieve (default: 5, max: 25)"
                        }
                    },
                    "required": ["query"]
                }
            }),
            json!({
                "name": "execute_tool",
                "description": "Executes a discovered tool by ID with validated parameters.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "tool_id": {
                            "type": "string",
                            "description": "ID of the target tool discovered via search_tool"
                        },
                        "params": {
                            "type": "object",
                            "description": "Parameters payload conforming to the tool's compact schema"
                        }
                    },
                    "required": ["tool_id", "params"]
                }
            }),
        ];

        if std::env::var("MCP_EXPOSE_REFRESH_TOOL").as_deref() == Ok("1") {
            tools.push(json!({
                "name": "refresh_tools",
                "description": "Triggers re-probing of downstream MCP child servers and refreshes the tool registry.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "server_id": {
                            "type": "string",
                            "description": "Optional server ID to refresh. If omitted, all servers are refreshed."
                        },
                        "restart_workers": {
                            "type": "boolean",
                            "description": "If true, evict and respawn pooled child workers before re-probing (default: false)."
                        }
                    }
                }
            }));
        }

        JsonRpcResponse::success(id, json!({ "tools": tools }))
    }

    async fn handle_tools_call(&self, id: Option<Value>, params: Value) -> JsonRpcResponse {
        let name = params.get("name").and_then(Value::as_str).unwrap_or("");
        let arguments = params.get("arguments").cloned().unwrap_or(json!({}));

        match name {
            "search_tool" => {
                let query = arguments.get("query").and_then(Value::as_str).unwrap_or("");
                let limit = (arguments.get("limit").and_then(Value::as_u64).unwrap_or(5) as usize)
                    .clamp(1, 25);

                let reg = self.registry.read().await;
                let hits = reg.search(query, limit);
                let mut content = vec![json!({
                    "type": "text",
                    "text": serde_json::to_string_pretty(&hits).unwrap_or_default()
                })];

                if hits.is_empty() {
                    let cats = reg.categories_summary();
                    content.push(json!({
                        "type": "text",
                        "text": format!("No direct keyword matches. Available top-level categories (name, tool_count): {:?}", cats)
                    }));
                }

                JsonRpcResponse::success(id, json!({ "content": content }))
            }
            "execute_tool" => {
                let tool_id = arguments
                    .get("tool_id")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let tool_params = arguments
                    .get("params")
                    .or_else(|| arguments.get("arguments"))
                    .cloned()
                    .unwrap_or(json!({}));

                let (tool_lookup, suggestions) = {
                    let reg = self.registry.read().await;
                    match reg.get_tool(tool_id) {
                        Some(t) => (Some(t), Vec::new()),
                        None => (None, reg.suggest_similar_ids(tool_id, 3)),
                    }
                };
                let tool = match tool_lookup {
                    Some(t) => t,
                    None => {
                        let hint = if suggestions.is_empty() {
                            "Call search_tool to discover available tools.".to_string()
                        } else {
                            format!(
                                "Did you mean one of: {:?}? Or call search_tool.",
                                suggestions
                            )
                        };
                        return JsonRpcResponse::success(
                            id,
                            json!({
                                "isError": true,
                                "content": [{
                                    "type": "text",
                                    "text": format!("Tool '{}' not found in registry. {}", tool_id, hint)
                                }]
                            }),
                        );
                    }
                };

                match self.dispatcher.dispatch(&tool, &tool_params).await {
                    Ok(result) => {
                        let pretty = serde_json::to_string_pretty(&result).unwrap_or_default();
                        let delimited = wrap_untrusted_output(&tool.id, &pretty);
                        JsonRpcResponse::success(
                            id,
                            json!({
                                "content": [
                                    { "type": "text", "text": delimited }
                                ]
                            }),
                        )
                    }
                    Err(e) => {
                        error!(error = %e, tool_id = %tool_id, "Execution dispatch failure");
                        JsonRpcResponse::success(
                            id,
                            json!({
                                "isError": true,
                                "content": [{
                                    "type": "text",
                                    "text": format!("Execution failed: {}", e)
                                }]
                            }),
                        )
                    }
                }
            }
            "refresh_tools" => {
                if std::env::var("MCP_EXPOSE_REFRESH_TOOL").as_deref() != Ok("1") {
                    return JsonRpcResponse::error(
                        id,
                        -32601,
                        "Unknown tool: refresh_tools (MCP_EXPOSE_REFRESH_TOOL is not enabled)"
                            .to_string(),
                    );
                }
                let server_id = arguments.get("server_id").and_then(Value::as_str);
                let restart_workers = arguments
                    .get("restart_workers")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                match &self.discovery_manager {
                    Some(mgr) => match mgr.refresh_with_options(restart_workers, server_id).await {
                        Ok(summary) => {
                            let text = serde_json::to_string_pretty(&summary).unwrap_or_default();
                            JsonRpcResponse::success(
                                id,
                                json!({
                                    "content": [{
                                        "type": "text",
                                        "text": text
                                    }]
                                }),
                            )
                        }
                        Err(e) => JsonRpcResponse::success(
                            id,
                            json!({
                                "isError": true,
                                "content": [{
                                    "type": "text",
                                    "text": format!("Refresh failed: {}", e)
                                }]
                            }),
                        ),
                    },
                    None => JsonRpcResponse::success(
                        id,
                        json!({
                            "isError": true,
                            "content": [{
                                "type": "text",
                                "text": "Discovery manager is not configured".to_string()
                            }]
                        }),
                    ),
                }
            }
            other => JsonRpcResponse::error(id, -32601, format!("Unknown tool: {}", other)),
        }
    }
}
