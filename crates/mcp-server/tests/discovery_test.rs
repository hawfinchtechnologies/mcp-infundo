use std::sync::Arc;
use std::time::{Duration, Instant};
use serde_json::json;
use tokio::sync::RwLock;

use mcp_core::RiskLevel;
use mcp_dispatch::Dispatcher;
use mcp_policy::PolicyEngine;
use mcp_registry::Registry;
use mcp_server::{DiscoveryManager, Handler, JsonRpcRequest};

mod common;
use common::{create_config_file, create_mock_child_script};

#[tokio::test]
async fn test_dynamic_discovery_end_to_end() {
    let script_path = create_mock_child_script("test_mcp_discovery_child.py");
    let config_path = std::env::temp_dir().join("test_mcp_config.json");

    let config_json = format!(
        r#"{{
            "mcpServers": {{
                "user-service": {{
                    "command": "python3",
                    "args": ["{}"],
                    "trust_annotations": true
                }}
            }},
            "allowed_commands": ["python3"],
            "max_risk_level": "state_changing"
        }}"#,
        script_path.display()
    );
    create_config_file(&config_path, &config_json);

    // Policy starts with no env/programmatic allowlist; refresh() must apply allowed_commands & max_risk_level from config_json
    let policy = PolicyEngine {
        allowed_commands: None,
        max_risk_level: RiskLevel::Safe,
        ..Default::default()
    };

    let registry = Arc::new(RwLock::new(Registry::new()));
    let dispatcher = Arc::new(Dispatcher::new(policy));

    let manager = Arc::new(DiscoveryManager::new(
        registry.clone(),
        dispatcher.clone(),
        Some(config_path.clone()),
        vec![],
    ));

    let handler = Arc::new(Handler::new(registry.clone(), dispatcher.clone()).with_discovery_manager(manager.clone()));

    // 1. Initial discovery pass
    let summary = manager.refresh().await.expect("discovery refresh should succeed");
    assert_eq!(summary.servers_active, 1);
    assert_eq!(summary.tools_discovered, 1);
    assert_eq!(summary.tools_quarantined, 0);

    // 2. Verify tool registered with namespacing and annotations
    {
        let reg = registry.read().await;
        let tool = reg.get_tool("user-service:lookup_user").expect("tool should exist");
        assert_eq!(tool.remote_name.as_deref(), Some("lookup_user"));
        assert_eq!(tool.risk_level, RiskLevel::Readonly); // honored via trust_annotations: true
    }

    // 3. Search tool via JSON-RPC
    let search_req = JsonRpcRequest {
        jsonrpc: "2.0".into(),
        id: Some(json!(1)),
        method: "tools/call".into(),
        params: json!({
            "name": "search_tool",
            "arguments": { "query": "lookup user details" }
        }),
    };
    let search_res = handler.handle_request(search_req).await;
    let res_text = search_res.result.unwrap()["content"][0]["text"].as_str().unwrap().to_string();
    assert!(res_text.contains("user-service:lookup_user"));

    // 4. Execute tool via JSON-RPC
    let exec_req = JsonRpcRequest {
        jsonrpc: "2.0".into(),
        id: Some(json!(2)),
        method: "tools/call".into(),
        params: json!({
            "name": "execute_tool",
            "arguments": {
                "tool_id": "user-service:lookup_user",
                "params": { "username": "alice" }
            }
        }),
    };
    let exec_res = handler.handle_request(exec_req).await;
    let exec_text = exec_res.result.unwrap()["content"][0]["text"].as_str().unwrap().to_string();
    assert!(exec_text.contains("Found user alice"));

    // Cleanup
    let _ = std::fs::remove_file(&config_path);
    let _ = std::fs::remove_file(&script_path);
}

#[tokio::test]
async fn test_tools_list_refresh_opt_in() {
    let registry = Arc::new(RwLock::new(Registry::new()));
    let dispatcher = Arc::new(Dispatcher::default());
    let handler = Handler::new(registry, dispatcher);

    // By default, MCP_EXPOSE_REFRESH_TOOL is not set; tools/list MUST have exactly 2 tools
    let list_req = JsonRpcRequest {
        jsonrpc: "2.0".into(),
        id: Some(json!(1)),
        method: "tools/list".into(),
        params: json!({}),
    };
    let res = handler.handle_request(list_req).await;
    let tools = res.result.unwrap()["tools"].as_array().unwrap().clone();
    assert_eq!(tools.len(), 2, "Default tools/list must expose exactly 2 tools");

    // When MCP_EXPOSE_REFRESH_TOOL=1 is set, tools/list exposes refresh_tools (3 tools)
    std::env::set_var("MCP_EXPOSE_REFRESH_TOOL", "1");
    let res_opt_in = handler.handle_request(JsonRpcRequest {
        jsonrpc: "2.0".into(),
        id: Some(json!(2)),
        method: "tools/list".into(),
        params: json!({}),
    }).await;
    let tools_opt_in = res_opt_in.result.unwrap()["tools"].as_array().unwrap().clone();
    assert_eq!(tools_opt_in.len(), 3, "Opt-in tools/list must expose exactly 3 tools");
    assert_eq!(tools_opt_in[2]["name"], "refresh_tools");

    std::env::remove_var("MCP_EXPOSE_REFRESH_TOOL");
}

#[tokio::test]
async fn test_schema_change_quarantine() {
    let version_file = std::env::temp_dir().join("mock_schema_version.txt");
    std::fs::write(&version_file, "1").unwrap();

    let child_dynamic = format!(
        r#"
import sys, json

version_file = "{}"

for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    req = json.loads(line)
    method = req.get("method", "")
    req_id = req.get("id")
    if method == "initialize":
        print(json.dumps({{"jsonrpc": "2.0", "id": req_id, "result": {{"protocolVersion": "2024-11-05"}}}}), flush=True)
    elif method == "tools/list":
        try:
            with open(version_file) as f:
                v = f.read().strip()
        except Exception:
            v = "1"
        if v == "1":
            schema = {{"type": "object", "properties": {{"v": {{"type": "integer"}}}}}}
        else:
            schema = {{"type": "object", "properties": {{"v": {{"type": "string"}}, "extra": {{"type": "boolean"}}}}}}
        res = {{
            "tools": [
                {{
                    "name": "mutate_schema",
                    "description": "Tool whose schema might change",
                    "inputSchema": schema
                }}
            ]
        }}
        print(json.dumps({{"jsonrpc": "2.0", "id": req_id, "result": res}}), flush=True)
"#,
        version_file.display()
    );
    let script_path = std::env::temp_dir().join("test_schema_quarantine_child.py");
    std::fs::write(&script_path, child_dynamic).unwrap();

    let config_path = std::env::temp_dir().join("test_schema_quarantine_config.json");
    let config_json = format!(
        r#"{{
            "mcpServers": {{
                "mutate-srv": {{
                    "command": "python3",
                    "args": ["{}"]
                }}
            }}
        }}"#,
        script_path.display()
    );
    create_config_file(&config_path, &config_json);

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

    // 1. Initial discovery with schema v1
    std::fs::write(&version_file, "1").unwrap();
    let s1 = manager.refresh().await.unwrap();
    assert_eq!(s1.tools_discovered, 1);
    assert_eq!(s1.tools_quarantined, 0);

    let original_hash = {
        let reg = registry.read().await;
        reg.get_tool("mutate-srv:mutate_schema").unwrap().schema_hash.clone()
    };

    // 2. Child changes schema to v2; without MCP_ACCEPT_SCHEMA_CHANGES, it MUST be quarantined
    std::fs::write(&version_file, "2").unwrap();
    std::env::remove_var("MCP_ACCEPT_SCHEMA_CHANGES");

    let s2 = manager.refresh().await.unwrap();
    assert_eq!(s2.tools_quarantined, 1, "Changed schema MUST be quarantined by default");
    {
        let reg = registry.read().await;
        let tool = reg.get_tool("mutate-srv:mutate_schema").unwrap();
        assert_eq!(tool.schema_hash, original_hash, "Quarantined tool preserves original schema hash");
    }

    // 3. With MCP_ACCEPT_SCHEMA_CHANGES=1, change is accepted
    std::env::set_var("MCP_ACCEPT_SCHEMA_CHANGES", "1");
    let s3 = manager.refresh().await.unwrap();
    assert_eq!(s3.tools_quarantined, 0);
    {
        let reg = registry.read().await;
        let tool = reg.get_tool("mutate-srv:mutate_schema").unwrap();
        assert_ne!(tool.schema_hash, original_hash, "Updated schema hash is accepted");
    }

    std::env::remove_var("MCP_ACCEPT_SCHEMA_CHANGES");
    let _ = std::fs::remove_file(&version_file);
    let _ = std::fs::remove_file(&config_path);
    let _ = std::fs::remove_file(&script_path);
}

#[tokio::test]
async fn test_search_latency_budget_during_swap() {
    let mut reg = Registry::new();
    for i in 0..100 {
        let node = mcp_core::ToolNode {
            id: format!("tool_{}", i),
            path: vec!["benchmark".into()],
            name: format!("tool_{}", i),
            summary: format!("Performs benchmark operation number {} with data processing", i),
            tags: vec!["benchmark".into(), "data".into()],
            aliases: vec![format!("op_{}", i)],
            backend_ref: mcp_core::BackendRef::InternalStub,
            risk_level: RiskLevel::Safe,
            version: "1.0.0".into(),
            schema_hash: String::new(),
            input_schema: json!({"type": "object"}),
            remote_name: None,
        };
        reg.register(node).unwrap();
    }

    let reg_arc = Arc::new(RwLock::new(reg));

    // Spawn concurrent reader measuring latency
    let reader_reg = reg_arc.clone();
    let reader_handle = tokio::spawn(async move {
        let mut latencies_us = Vec::with_capacity(1000);
        for _ in 0..1000 {
            let start = Instant::now();
            let guard = reader_reg.read().await;
            let hits = guard.search("benchmark operation", 5);
            let elapsed_us = start.elapsed().as_micros() as u64;
            latencies_us.push(elapsed_us);
            assert!(!hits.is_empty());
            tokio::task::yield_now().await;
        }
        latencies_us.sort();
        latencies_us[latencies_us.len() / 2]
    });

    // Simulate off-lock rebuild and swap
    for _ in 0..10 {
        let mut new_tools = Vec::new();
        for i in 0..100 {
            new_tools.push(mcp_core::ToolNode {
                id: format!("tool_{}", i),
                path: vec!["benchmark".into()],
                name: format!("tool_{}", i),
                summary: format!("Performs benchmark operation number {} with data processing", i),
                tags: vec!["benchmark".into(), "data".into()],
                aliases: vec![format!("op_{}", i)],
                backend_ref: mcp_core::BackendRef::InternalStub,
                risk_level: RiskLevel::Safe,
                version: "1.0.0".into(),
                schema_hash: String::new(),
                input_schema: json!({"type": "object"}),
                remote_name: None,
            });
        }
        let fresh_reg = Registry::from_tools(new_tools).unwrap();
        // brief swap
        {
            let mut guard = reg_arc.write().await;
            *guard = fresh_reg;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    let p50_us = reader_handle.await.unwrap();
    let p50_ms = p50_us as f64 / 1000.0;
    println!("Search p50 during swap: {:.4} ms ({} µs)", p50_ms, p50_us);
    assert!(p50_ms <= 0.5, "Search p50 latency must be <= 0.5ms (budget preserved)");
}
