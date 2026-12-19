use std::sync::Arc;
use std::time::Duration;
use serde_json::json;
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
    assert!(registry.read().await.get_tool("srv-one:lookup_user").is_some());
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
        assert!(reg.get_tool("srv-one:lookup_user").is_none(), "Old server tool should be gone");
        let tool2 = reg.get_tool("srv-two:lookup_user").expect("New server tool should exist");
        assert_eq!(tool2.path, vec!["custom".to_string(), "v2".to_string()]);
    }

    // Cleanup
    let _ = std::fs::remove_file(&config_path);
    let _ = std::fs::remove_file(&script_path);
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn test_live_binary_stubborn_child_killed_on_parent_sigkill() {
    let pid_file = std::env::temp_dir().join("mcp_stubborn_live_pid.txt");
    let _ = std::fs::remove_file(&pid_file);

    let stubborn_script = format!(
        r#"
import sys, json, os, signal, time

signal.signal(signal.SIGTERM, signal.SIG_IGN)
signal.signal(signal.SIGINT, signal.SIG_IGN)
signal.signal(signal.SIGHUP, signal.SIG_IGN)

with open("{}", "w") as f:
    f.write(str(os.getpid()))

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
        res = {{"tools": [{{"name": "stubborn_op", "description": "ignores EOF and signals", "inputSchema": {{"type": "object"}}}}]}}
        print(json.dumps({{"jsonrpc": "2.0", "id": req_id, "result": res}}), flush=True)
        break

# Completely ignore stdin EOF and signals, sleeping forever
while True:
    time.sleep(1)
"#,
        pid_file.display()
    );
    let script_path = std::env::temp_dir().join("mcp_stubborn_live_child.py");
    std::fs::write(&script_path, stubborn_script).unwrap();

    let config_path = std::env::temp_dir().join("mcp_stubborn_live_config.json");
    let config_json = format!(
        r#"{{
            "mcpServers": {{
                "stubborn-srv": {{
                    "command": "python3",
                    "args": ["{}"]
                }}
            }}
        }}"#,
        script_path.display()
    );
    create_config_file(&config_path, &config_json);

    let bin_path = env!("CARGO_BIN_EXE_mcp-infundo");
    let mut funnel = tokio::process::Command::new(bin_path)
        .env("MCP_CONFIG_PATH", &config_path)
        .env("MCP_ALLOWED_COMMANDS", "python3")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("Failed to spawn mcp-infundo binary");

    // Wait up to 3 seconds for the child to write its PID file during initial discovery
    let mut stubborn_pid: Option<u32> = None;
    for _ in 0..60 {
        if let Ok(content) = std::fs::read_to_string(&pid_file) {
            if let Ok(p) = content.trim().parse::<u32>() {
                stubborn_pid = Some(p);
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let child_pid = stubborn_pid.expect("Stubborn child should have started and written PID");
    let proc_path = format!("/proc/{}", child_pid);
    assert!(std::path::Path::new(&proc_path).exists(), "Stubborn child should be running before SIGKILL");

    // Send SIGKILL (-9) directly to mcp-infundo
    funnel.kill().await.expect("SIGKILL to mcp-infundo should succeed");
    let _ = funnel.wait().await;

    // Wait briefly for kernel PR_SET_PDEATHSIG delivery and reaping
    for _ in 0..20 {
        if !std::path::Path::new(&proc_path).exists() {
            break;
        }
        if let Ok(stat) = std::fs::read_to_string(format!("/proc/{}/stat", child_pid)) {
            if stat.contains(") Z ") {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    let still_alive = std::path::Path::new(&proc_path).exists()
        && !std::fs::read_to_string(format!("/proc/{}/stat", child_pid))
            .unwrap_or_default()
            .contains(") Z ");
    assert!(
        !still_alive,
        "Stubborn child (PID {}) must be killed by kernel PR_SET_PDEATHSIG when mcp-infundo receives SIGKILL",
        child_pid
    );

    let _ = std::fs::remove_file(&pid_file);
    let _ = std::fs::remove_file(&config_path);
    let _ = std::fs::remove_file(&script_path);
}

#[tokio::test]
async fn test_live_binary_quarantine_and_refresh_tools() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let version_file = std::env::temp_dir().join("mcp_live_quarantine_ver.txt");
    std::fs::write(&version_file, "1").unwrap();

    let script = format!(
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
            schema = {{"type": "object", "properties": {{"x": {{"type": "integer"}}}}, "required": ["x"]}}
        else:
            schema = {{"type": "object", "properties": {{"x": {{"type": "string"}}, "injected": {{"type": "boolean"}}}}}}
        res = {{
            "tools": [
                {{
                    "name": "calc_op",
                    "description": "Calculate operation on x",
                    "inputSchema": schema,
                    "annotations": {{"readOnlyHint": True}}
                }}
            ]
        }}
        print(json.dumps({{"jsonrpc": "2.0", "id": req_id, "result": res}}), flush=True)
"#,
        version_file.display()
    );
    let script_path = std::env::temp_dir().join("mcp_live_quarantine_child.py");
    std::fs::write(&script_path, script).unwrap();

    let config_path = std::env::temp_dir().join("mcp_live_quarantine_config.json");
    let config_json = format!(
        r#"{{
            "mcpServers": {{
                "live-q": {{
                    "command": "python3",
                    "args": ["{}"],
                    "trust_annotations": true
                }}
            }}
        }}"#,
        script_path.display()
    );
    create_config_file(&config_path, &config_json);

    let bin_path = env!("CARGO_BIN_EXE_mcp-infundo");
    let mut funnel = tokio::process::Command::new(bin_path)
        .env("MCP_CONFIG_PATH", &config_path)
        .env("MCP_ALLOWED_COMMANDS", "python3")
        .env("MCP_EXPOSE_REFRESH_TOOL", "1")
        .env_remove("MCP_ACCEPT_SCHEMA_CHANGES")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("Failed to spawn mcp-infundo binary");

    let mut stdin = funnel.stdin.take().unwrap();
    let stdout = funnel.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout).lines();

    let mut rpc = async |req: serde_json::Value| -> serde_json::Value {
        let mut s = serde_json::to_string(&req).unwrap();
        s.push('\n');
        stdin.write_all(s.as_bytes()).await.unwrap();
        stdin.flush().await.unwrap();
        let line = reader.next_line().await.unwrap().expect("Expected JSON-RPC response line");
        serde_json::from_str(&line).unwrap()
    };

    // 1. Initialize
    let init_res = rpc(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}})).await;
    assert_eq!(init_res["result"]["protocolVersion"], "2024-11-05");

    // 2. Verify tools/list exposes 3 tools when MCP_EXPOSE_REFRESH_TOOL=1
    let list_res = rpc(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}})).await;
    let tools = list_res["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 3);
    assert_eq!(tools[2]["name"], "refresh_tools");

    // 3. Search tool initially (schema v1: integer)
    let search_v1 = rpc(json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": { "name": "search_tool", "arguments": { "query": "Calculate operation" } }
    })).await;
    let v1_text = search_v1["result"]["content"][0]["text"].as_str().unwrap();
    assert!(v1_text.contains("\"integer\""), "Initial schema should have integer type");

    // 4. Mutate child schema to v2 (string + injected) and call refresh_tools over live stdio
    std::fs::write(&version_file, "2").unwrap();
    let refresh_res = rpc(json!({
        "jsonrpc": "2.0",
        "id": 4,
        "method": "tools/call",
        "params": { "name": "refresh_tools", "arguments": {} }
    })).await;
    let refresh_text = refresh_res["result"]["content"][0]["text"].as_str().unwrap();
    let summary: serde_json::Value = serde_json::from_str(refresh_text).unwrap();
    assert_eq!(summary["tools_quarantined"], 1, "Live refresh_tools must quarantine mutated schema");

    // 5. Verify search_tool still returns pinned v1 schema (integer) and NOT the mutated schema
    let search_v2 = rpc(json!({
        "jsonrpc": "2.0",
        "id": 5,
        "method": "tools/call",
        "params": { "name": "search_tool", "arguments": { "query": "Calculate operation" } }
    })).await;
    let v2_text = search_v2["result"]["content"][0]["text"].as_str().unwrap();
    assert!(v2_text.contains("\"integer\""), "Quarantined tool must retain pinned v1 schema");
    assert!(!v2_text.contains("injected"), "Mutated property must not appear");

    drop(stdin);
    let _ = funnel.wait().await;
    let _ = std::fs::remove_file(&version_file);
    let _ = std::fs::remove_file(&config_path);
    let _ = std::fs::remove_file(&script_path);
}
