use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::{Mutex as AsyncMutex, RwLock};
use tracing::{error, info, warn};

use mcp_core::{validate_server_id, BackendRef, ChildServerConfig, ToolNode};
use mcp_dispatch::Dispatcher;
use mcp_registry::{load_server_config_from_file, Registry};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoverySummary {
    pub servers_probed: usize,
    pub servers_active: usize,
    pub tools_discovered: usize,
    pub tools_quarantined: usize,
    pub duration_ms: f64,
}

pub struct DiscoveryManager {
    registry: Arc<RwLock<Registry>>,
    dispatcher: Arc<Dispatcher>,
    config_path: Option<PathBuf>,
    static_tools: Vec<ToolNode>,
    single_flight: AsyncMutex<()>,
    last_servers: StdMutex<HashMap<String, ChildServerConfig>>,
}

impl DiscoveryManager {
    pub fn new(
        registry: Arc<RwLock<Registry>>,
        dispatcher: Arc<Dispatcher>,
        config_path: Option<PathBuf>,
        static_tools: Vec<ToolNode>,
    ) -> Self {
        Self {
            registry,
            dispatcher,
            config_path,
            static_tools,
            single_flight: AsyncMutex::new(()),
            last_servers: StdMutex::new(HashMap::new()),
        }
    }

    pub fn config_path(&self) -> Option<&PathBuf> {
        self.config_path.as_ref()
    }

    /// Triggers discovery across configured downstream MCP servers.
    /// Serialized by a single-flight mutex.
    pub async fn refresh(&self) -> Result<DiscoverySummary, String> {
        self.refresh_with_options(false, None).await
    }

    /// Triggers discovery, optionally force-restarting pooled workers (all or one `target_server`).
    pub async fn refresh_with_options(
        &self,
        restart_workers: bool,
        target_server: Option<&str>,
    ) -> Result<DiscoverySummary, String> {
        let _guard = self.single_flight.lock().await;
        let start = Instant::now();

        let config_path = match &self.config_path {
            Some(p) => p,
            None => {
                return Ok(DiscoverySummary {
                    servers_probed: 0,
                    servers_active: 0,
                    tools_discovered: 0,
                    tools_quarantined: 0,
                    duration_ms: start.elapsed().as_secs_f64() * 1000.0,
                });
            }
        };

        info!(config_path = %config_path.display(), "Starting dynamic child server discovery");

        let config_file = load_server_config_from_file(config_path).map_err(|e| {
            format!(
                "Failed to load server configuration at {}: {}",
                config_path.display(),
                e
            )
        })?;
        self.dispatcher.policy().apply_server_config(&config_file);

        // 1. Detect removed or modified servers to evict old workers from dispatch pool
        let to_evict: Vec<(String, ChildServerConfig)> = {
            let mut previous_servers = self.last_servers.lock().unwrap_or_else(|p| p.into_inner());
            let mut evict_list = Vec::new();
            for (old_id, old_cfg) in previous_servers.iter() {
                let force_this =
                    restart_workers && target_server.map(|t| t == old_id).unwrap_or(true);
                let should_evict = force_this
                    || match config_file.servers.get(old_id) {
                        Some(new_cfg) => {
                            new_cfg.disabled
                                || new_cfg.command != old_cfg.command
                                || new_cfg.args != old_cfg.args
                                || new_cfg.env != old_cfg.env
                        }
                        None => true,
                    };

                if should_evict {
                    evict_list.push((old_id.clone(), old_cfg.clone()));
                }
            }
            *previous_servers = config_file.servers.clone();
            evict_list
        };

        for (old_id, old_cfg) in to_evict {
            info!(server_id = %old_id, "Evicting old child server workers from connection pool");
            self.dispatcher.evict_server(&old_cfg).await;
        }

        // 2. Prepare servers to probe
        let mut servers_to_probe = Vec::new();
        for (server_id, server_cfg) in config_file.servers {
            if server_cfg.disabled {
                info!(server_id = %server_id, "Server is disabled; skipping");
                continue;
            }

            if let Err(e) = validate_server_id(&server_id) {
                warn!(server_id = %server_id, error = %e, "Server ID invalid; skipping");
                continue;
            }

            servers_to_probe.push((server_id, server_cfg));
        }

        let total_servers_to_probe = servers_to_probe.len();

        // 3. Concurrent probing with failure isolation
        let mut probe_handles = Vec::new();
        for (server_id, server_cfg) in servers_to_probe {
            let dispatcher = Arc::clone(&self.dispatcher);
            probe_handles.push(tokio::spawn(async move {
                let res = dispatcher.probe_server(&server_id, &server_cfg).await;
                (server_id, server_cfg, res)
            }));
        }

        let mut discovered_tool_nodes: Vec<ToolNode> = Vec::new();
        let mut active_servers_count = 0;

        for handle in probe_handles {
            match handle.await {
                Ok((server_id, server_cfg, Ok(tools))) => {
                    active_servers_count += 1;
                    info!(
                        server_id = %server_id,
                        tool_count = tools.len(),
                        "Successfully probed child server"
                    );

                    let mut env_vec: Vec<(String, String)> = server_cfg
                        .env
                        .iter()
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect();
                    env_vec.sort();

                    for tool in tools {
                        let tool_id = format!("{}:{}", server_id, tool.name);
                        let risk_level = self
                            .dispatcher
                            .policy()
                            .resolve_discovered_tool_risk(&server_cfg, &tool);
                        let schema_hash = mcp_registry::compute_schema_hash(&tool.input_schema);

                        let max_output_bytes = server_cfg
                            .max_output_bytes_overrides
                            .get(&tool.name)
                            .copied()
                            .or(server_cfg.default_max_output_bytes)
                            .filter(|&n| n > 0);
                        let node = ToolNode {
                            id: tool_id.clone(),
                            path: server_cfg.category.clone().unwrap_or_else(|| {
                                vec!["discovered".to_string(), server_id.clone()]
                            }),
                            name: tool_id.clone(),
                            summary: tool.description.unwrap_or_default(),
                            tags: vec!["discovered".to_string(), server_id.clone()],
                            aliases: vec![
                                tool.name.clone(),
                                format!("{}_{}", server_id, tool.name),
                            ],
                            backend_ref: BackendRef::Stdio {
                                command: server_cfg.command.clone(),
                                args: server_cfg.args.clone(),
                                env: env_vec.clone(),
                            },
                            risk_level,
                            version: "1.0.0".to_string(),
                            schema_hash,
                            input_schema: tool.input_schema,
                            remote_name: Some(tool.name),
                            max_output_bytes,
                        };

                        discovered_tool_nodes.push(node);
                    }
                }
                Ok((server_id, _cfg, Err(e))) => {
                    warn!(
                        server_id = %server_id,
                        error = %e,
                        "Child server probe failed; isolating failure and continuing"
                    );
                }
                Err(e) => {
                    error!(error = %e, "Child server probe task panicked");
                }
            }
        }

        // 4. Schema change quarantine check against current registry
        let current_tools = self.registry.read().await.tools().clone();
        let accept_schema_changes =
            std::env::var("MCP_ACCEPT_SCHEMA_CHANGES").as_deref() == Ok("1");
        let mut quarantined_count = 0;
        let mut final_tools = Vec::new();

        for candidate in discovered_tool_nodes {
            if let Some(existing) = current_tools.get(&candidate.id) {
                if existing.schema_hash != candidate.schema_hash {
                    if accept_schema_changes {
                        info!(
                            tool_id = %candidate.id,
                            "Accepted updated schema for discovered tool (MCP_ACCEPT_SCHEMA_CHANGES=1)"
                        );
                        final_tools.push(candidate);
                    } else {
                        warn!(
                            tool_id = %candidate.id,
                            old_hash = %existing.schema_hash,
                            new_hash = %candidate.schema_hash,
                            "Tool schema changed on refresh; quarantining tool (preserving previous definition)"
                        );
                        quarantined_count += 1;
                        final_tools.push((**existing).clone());
                    }
                } else {
                    final_tools.push(candidate);
                }
            } else {
                final_tools.push(candidate);
            }
        }

        // 5. Append static baseline tools
        for static_tool in &self.static_tools {
            final_tools.push(static_tool.clone());
        }

        let discovered_count = final_tools.len().saturating_sub(self.static_tools.len());

        // 6. Build fresh registry off-lock
        let new_registry = Registry::from_tools(final_tools)
            .map_err(|e| format!("Failed to build fresh registry: {}", e))?;

        // 7. Atomic swap under brief write lock
        {
            let mut guard = self.registry.write().await;
            *guard = new_registry;
        }

        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        info!(
            tools_discovered = discovered_count,
            tools_quarantined = quarantined_count,
            active_servers = active_servers_count,
            duration_ms = elapsed,
            "Dynamic discovery completed successfully; registry swapped"
        );

        Ok(DiscoverySummary {
            servers_probed: total_servers_to_probe,
            servers_active: active_servers_count,
            tools_discovered: discovered_count,
            tools_quarantined: quarantined_count,
            duration_ms: elapsed,
        })
    }

    /// Lightweight background task monitoring configuration file mtime every 2s (debounced).
    pub fn spawn_config_watcher(self: Arc<Self>) {
        let config_path = match &self.config_path {
            Some(p) => p.clone(),
            None => return,
        };

        tokio::spawn(async move {
            let mut last_mtime: Option<SystemTime> = std::fs::metadata(&config_path)
                .and_then(|m| m.modified())
                .ok();

            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;

                let current_mtime = std::fs::metadata(&config_path)
                    .and_then(|m| m.modified())
                    .ok();

                if current_mtime.is_some() && current_mtime != last_mtime {
                    // 200ms debounce
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    last_mtime = std::fs::metadata(&config_path)
                        .and_then(|m| m.modified())
                        .ok();

                    info!(config_path = %config_path.display(), "Configuration file modification detected; triggering reload");
                    if let Err(e) = self.refresh().await {
                        error!(error = %e, "Failed to reload configuration after modification");
                    }
                }
            }
        });
    }

    /// Spawns SIGHUP signal listener on Unix platforms to trigger dynamic tool refresh.
    pub fn spawn_sighup_handler(self: Arc<Self>) {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{signal, SignalKind};
            tokio::spawn(async move {
                if let Ok(mut stream) = signal(SignalKind::hangup()) {
                    while stream.recv().await.is_some() {
                        info!("Received SIGHUP signal; restarting pooled workers and refreshing tools");
                        if let Err(e) = self.refresh_with_options(true, None).await {
                            error!(error = %e, "SIGHUP-triggered refresh failed");
                        }
                    }
                }
            });
        }
    }
}
