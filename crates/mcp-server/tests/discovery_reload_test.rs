use std::sync::Arc;
use tokio::sync::RwLock;

use mcp_dispatch::Dispatcher;
use mcp_policy::PolicyEngine;
use mcp_registry::Registry;
use mcp_server::DiscoveryManager;

mod common;
use common::{create_config_file, create_mock_child_script};

#[tokio::test]
async fn test_dynamic_config_hot_reload_and_eviction() {
    let script_path = create_mock_child_script("test_mcp_eviction_child.py");
    let config_path = std::env::temp_dir().join("test_mcp_eviction_config.json");

    let config_v1 = format!(
        r#"{{
            "mcpServers": {{
                "srv-one": {{
                    "command": "python3",
                    "args": ["{}"]
                }}
            }}
        }}"#,
        script_path.display()
    );
    create_config_file(&config_path, &config_v1);

    let python_bin = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|d| d.join("python3"))
        .find(|p| p.is_file())
        .unwrap()
        .to_string_lossy()
        .to_string();

    let policy = PolicyEngine::new().with_allowed_commands(vec![python_bin]);
    let registry = Arc::new(RwLock::new(Registry::new()));
    let dispatcher = Arc::new(Dispatcher::new(policy));

    let manager = Arc::new(DiscoveryManager::new(
        registry.clone(),
        dispatcher.clone(),
        Some(config_path.clone()),
        vec![],
    ));

    // 1. Initial discovery with srv-one
    let s1 = manager.refresh().await.unwrap();
    assert_eq!(s1.servers_active, 1);
    assert!(registry
        .read()
        .await
        .get_tool("srv-one:lookup_user")
        .is_some());
    let active_pids_before = dispatcher.stdio_pool().active_pids().await;
    assert_eq!(active_pids_before.len(), 1);

    // 2. Update config to replace srv-one with srv-two (with different category or args)
    let config_v2 = format!(
        r#"{{
            "mcpServers": {{
                "srv-two": {{
                    "command": "python3",
                    "args": ["{}"],
                    "category": ["custom", "v2"]
                }}
            }}
        }}"#,
        script_path.display()
    );
    create_config_file(&config_path, &config_v2);

    let s2 = manager.refresh().await.unwrap();
    assert_eq!(s2.servers_active, 1);
    {
        let reg = registry.read().await;
        assert!(
            reg.get_tool("srv-one:lookup_user").is_none(),
            "Old server tool should be gone"
        );
        let tool2 = reg
            .get_tool("srv-two:lookup_user")
            .expect("New server tool should exist");
        assert_eq!(tool2.path, vec!["custom".to_string(), "v2".to_string()]);
    }

    // Cleanup
    let _ = std::fs::remove_file(&config_path);
    let _ = std::fs::remove_file(&script_path);
}
