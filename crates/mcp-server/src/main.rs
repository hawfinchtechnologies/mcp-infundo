use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::RwLock;
use tracing::{info, warn};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

use mcp_core::{BackendRef, RiskLevel, ToolNode};
use mcp_dispatch::Dispatcher;
use mcp_policy::PolicyEngine;
use mcp_registry::Registry;
use mcp_server::{run_stdio_server, DiscoveryManager, Handler};

fn seed_sample_tools(registry: &mut Registry) {
    registry
        .register(ToolNode {
            id: "image_generate".to_string(),
            path: vec!["media".into(), "image".into(), "generate".into()],
            name: "image_generate".to_string(),
            summary: "Generates high quality images from text prompts".to_string(),
            tags: vec![
                "image".into(),
                "art".into(),
                "diffusion".into(),
                "visual".into(),
            ],
            aliases: vec!["create_image".into(), "text_to_image".into()],
            backend_ref: BackendRef::InternalStub,
            risk_level: RiskLevel::Safe,
            version: "1.0.0".to_string(),
            schema_hash: "".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "prompt": { "type": "string", "description": "Image description" },
                    "width": { "type": "integer" },
                    "height": { "type": "integer" }
                },
                "required": ["prompt"]
            }),
            remote_name: None,
            max_output_bytes: None,
        })
        .expect("Failed to seed image_generate");

    registry
        .register(ToolNode {
            id: "fs_read_file".to_string(),
            path: vec!["filesystem".into(), "read".into()],
            name: "fs_read_file".to_string(),
            summary: "Reads content from a local file path".to_string(),
            tags: vec!["file".into(), "io".into(), "read".into()],
            aliases: vec!["read_file".into(), "cat".into()],
            backend_ref: BackendRef::InternalStub,
            risk_level: RiskLevel::Readonly,
            version: "1.0.0".to_string(),
            schema_hash: "".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" }
                },
                "required": ["path"]
            }),
            remote_name: None,
            max_output_bytes: None,
        })
        .expect("Failed to seed fs_read_file");
}

fn resolve_manifest_path(
    has_config_path: bool,
) -> Result<Option<PathBuf>, Box<dyn std::error::Error>> {
    if let Ok(path_str) = std::env::var("MCP_MANIFEST_PATH") {
        let p = PathBuf::from(&path_str);
        if p.exists() {
            return Ok(Some(p));
        }
        return Err(format!(
            "MCP_MANIFEST_PATH was explicitly set to '{}' but the file does not exist",
            path_str
        )
        .into());
    }

    if has_config_path {
        return Ok(None);
    }

    // Production requires an explicit manifest or config; implicit lookup is a dev-only convenience.
    if std::env::var("MCP_DEV_SEED_TOOLS").is_err() {
        return Err("Either MCP_CONFIG_PATH or MCP_MANIFEST_PATH is required (or export MCP_DEV_SEED_TOOLS=1 for dev mode).".into());
    }

    let candidates = [
        PathBuf::from("benches/data/1000_tools_manifest.json"),
        PathBuf::from("benches/data/100_tools_manifest.json"),
    ];
    Ok(candidates.into_iter().find(|c| c.exists()))
}

fn resolve_config_path() -> Result<Option<PathBuf>, Box<dyn std::error::Error>> {
    if let Ok(path_str) = std::env::var("MCP_CONFIG_PATH") {
        let p = PathBuf::from(&path_str);
        if p.exists() {
            return Ok(Some(p));
        }
        return Err(format!(
            "MCP_CONFIG_PATH was explicitly set to '{}' but the file does not exist",
            path_str
        )
        .into());
    }
    Ok(None)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let stderr_layer = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stderr)
        .with_target(true);

    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive(tracing::Level::INFO.into()),
        )
        .with(stderr_layer)
        .init();

    info!("Initializing Edge MCP Proxy Server...");

    let config_path = resolve_config_path()?;
    let manifest_path = resolve_manifest_path(config_path.is_some())?;

    let mut registry = Registry::new();
    match manifest_path {
        Some(path) => {
            info!(path = %path.display(), "Loading tools from manifest");
            mcp_registry::load_manifest_into_registry(
                &mut registry,
                path.to_str().unwrap_or_default(),
            )
            .map_err(|e| format!("Failed to load manifest at {}: {}", path.display(), e))?;
        }
        None => {
            if config_path.is_none() {
                info!("MCP_DEV_SEED_TOOLS enabled; seeding sample tools");
                seed_sample_tools(&mut registry);
            }
        }
    }
    info!(
        tool_count = registry.tool_count(),
        "Initial baseline tools loaded into graph"
    );

    let static_tools: Vec<ToolNode> = registry
        .all_tools()
        .into_iter()
        .map(|t| (*t).clone())
        .collect();
    let registry_arc = Arc::new(RwLock::new(registry));
    let policy = PolicyEngine::default();
    if let Some(ref cfg_path) = config_path {
        if let Ok(cfg) = mcp_registry::load_server_config_from_file(cfg_path) {
            policy.apply_server_config(&cfg);
        }
    }
    if !policy.has_allowed_commands() {
        warn!("MCP_ALLOWED_COMMANDS is not set: all stdio backends will be refused (default-deny)");
    }
    let dispatcher = Arc::new(Dispatcher::new(policy));

    let discovery_mgr = Arc::new(DiscoveryManager::new(
        registry_arc.clone(),
        dispatcher.clone(),
        config_path.clone(),
        static_tools,
    ));

    // Bounded startup discovery if config path is provided
    if config_path.is_some() {
        let startup_timeout_ms = std::env::var("MCP_STARTUP_DISCOVERY_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(15_000);

        info!(
            timeout_ms = startup_timeout_ms,
            "Running initial dynamic child server discovery"
        );
        let mgr = discovery_mgr.clone();
        match tokio::time::timeout(Duration::from_millis(startup_timeout_ms), mgr.refresh()).await {
            Ok(Ok(summary)) => {
                info!(
                    discovered = summary.tools_discovered,
                    active_servers = summary.servers_active,
                    duration_ms = summary.duration_ms,
                    "Initial dynamic discovery completed successfully"
                );
            }
            Ok(Err(e)) => {
                warn!(error = %e, "Initial dynamic discovery returned error");
            }
            Err(_) => {
                warn!(
                    timeout_ms = startup_timeout_ms,
                    "Initial dynamic discovery exceeded deadline; finishing in background"
                );
                let bg_mgr = discovery_mgr.clone();
                tokio::spawn(async move {
                    let _ = bg_mgr.refresh().await;
                });
            }
        }

        discovery_mgr.clone().spawn_config_watcher();
        discovery_mgr.clone().spawn_sighup_handler();
    }

    let handler =
        Arc::new(Handler::new(registry_arc, dispatcher).with_discovery_manager(discovery_mgr));

    let res = run_stdio_server(Arc::clone(&handler)).await;
    handler.shutdown().await;
    res?;

    Ok(())
}
