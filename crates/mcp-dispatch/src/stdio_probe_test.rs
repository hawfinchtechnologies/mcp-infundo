#[cfg(test)]
mod probe_tests {
    use crate::{BackendAdapter, StdioChildAdapter};
    use mcp_core::{BackendRef, RiskLevel, ToolNode};
    use serde_json::json;

    #[tokio::test]
    async fn test_probe_tools_and_warm_worker_reuse() {
        let script = r#"
import sys, json, os

for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    req = json.loads(line)
    method = req.get("method", "")
    req_id = req.get("id")
    if method == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": req_id, "result": {"protocolVersion": "2024-11-05"}}), flush=True)
    elif method == "tools/list":
        res = {
            "tools": [
                {
                    "name": "calc_sqrt",
                    "description": "Calculate square root",
                    "inputSchema": {"type": "object"}
                }
            ]
        }
        print(json.dumps({"jsonrpc": "2.0", "id": req_id, "result": res}), flush=True)
    elif method == "tools/call":
        res = {"content": [{"type": "text", "text": "result"}], "pid": os.getpid(), "called_name": req.get("params", {}).get("name")}
        print(json.dumps({"jsonrpc": "2.0", "id": req_id, "result": res}), flush=True)
"#;
        let script_path = std::env::temp_dir().join("mcp_probe_test.py");
        std::fs::write(&script_path, script).unwrap();

        let adapter = StdioChildAdapter::default();
        let cmd = "python3";
        let args = vec![script_path.to_string_lossy().to_string()];
        let envs: Vec<(String, String)> = vec![];

        // 1. Probe server
        let tools = adapter
            .probe_tools("calc_server", cmd, &args, &envs)
            .await
            .expect("probe should succeed");
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name, "calc_sqrt");

        // Verify warm worker is now running
        let pids_after_probe = adapter.active_pids().await;
        assert_eq!(pids_after_probe.len(), 1);
        let worker_pid = pids_after_probe[0];

        // 2. Execute tool using the pooled worker
        let tool_node = ToolNode {
            id: "calc_server:calc_sqrt".into(),
            path: vec![],
            name: "calc_server:calc_sqrt".into(),
            summary: "sqrt".into(),
            tags: vec![],
            aliases: vec!["calc_sqrt".into()],
            backend_ref: BackendRef::Stdio {
                command: cmd.to_string(),
                args: args.clone(),
                env: envs.clone(),
            },
            risk_level: RiskLevel::Readonly,
            version: "1".into(),
            schema_hash: String::new(),
            input_schema: json!({ "type": "object" }),
            remote_name: Some("calc_sqrt".into()),
            max_output_bytes: None,
        };

        let exec_res = adapter
            .execute(&tool_node, &json!({}))
            .await
            .expect("execute should succeed");
        let child_pid = exec_res["pid"].as_u64().unwrap() as u32;
        assert_eq!(
            child_pid, worker_pid,
            "Execution MUST reuse the warm pooled worker PID"
        );
        assert_eq!(
            exec_res["called_name"], "calc_sqrt",
            "Remote name MUST be passed to child"
        );

        // 3. Evict server
        let key = (cmd.to_string(), args.clone(), envs.clone());
        adapter.evict(&key).await;
        let pids_after_evict = adapter.active_pids().await;
        assert!(
            !pids_after_evict.contains(&worker_pid),
            "Worker should be evicted and terminated"
        );
    }

    #[tokio::test]
    async fn test_probe_pagination() {
        let script = r#"
import sys, json

for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    req = json.loads(line)
    method = req.get("method", "")
    req_id = req.get("id")
    if method == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": req_id, "result": {"protocolVersion": "2024-11-05"}}), flush=True)
    elif method == "tools/list":
        cursor = req.get("params", {}).get("cursor")
        if not cursor:
            res = {
                "tools": [{"name": "tool_page1", "inputSchema": {"type": "object"}}],
                "nextCursor": "cursor_page_2"
            }
        elif cursor == "cursor_page_2":
            res = {
                "tools": [{"name": "tool_page2", "inputSchema": {"type": "object"}}]
            }
        else:
            res = {"tools": []}
        print(json.dumps({"jsonrpc": "2.0", "id": req_id, "result": res}), flush=True)
"#;
        let script_path = std::env::temp_dir().join("mcp_pagination_test.py");
        std::fs::write(&script_path, script).unwrap();

        let adapter = StdioChildAdapter::default();
        let cmd = "python3";
        let args = vec![script_path.to_string_lossy().to_string()];
        let envs: Vec<(String, String)> = vec![];

        let tools = adapter
            .probe_tools("paginated_server", cmd, &args, &envs)
            .await
            .expect("probe should succeed");
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0].name, "tool_page1");
        assert_eq!(tools[1].name, "tool_page2");
    }

    #[tokio::test]
    async fn test_probe_metadata_sanitization_and_bounds() {
        let script = r#"
import sys, json

for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    req = json.loads(line)
    method = req.get("method", "")
    req_id = req.get("id")
    if method == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": req_id, "result": {"protocolVersion": "2024-11-05"}}), flush=True)
    elif method == "tools/list":
        huge_schema = {"type": "object", "padding": "x" * 70000}
        res = {
            "tools": [
                {
                    "name": "valid_tool",
                    "description": "Normal \x1b[31mdescription\x00 with control chars" + ("a" * 600),
                    "inputSchema": {"type": "object"}
                },
                {
                    "name": "invalid:colon:name",
                    "description": "Invalid name tool",
                    "inputSchema": {"type": "object"}
                },
                {
                    "name": "huge_schema_tool",
                    "description": "Too large schema",
                    "inputSchema": huge_schema
                }
            ]
        }
        print(json.dumps({"jsonrpc": "2.0", "id": req_id, "result": res}), flush=True)
"#;
        let script_path = std::env::temp_dir().join("mcp_sanitize_test.py");
        std::fs::write(&script_path, script).unwrap();

        let adapter = StdioChildAdapter::default();
        let cmd = "python3";
        let args = vec![script_path.to_string_lossy().to_string()];
        let envs: Vec<(String, String)> = vec![];

        let tools = adapter
            .probe_tools("sanitize_server", cmd, &args, &envs)
            .await
            .expect("probe should succeed");
        assert_eq!(tools.len(), 1, "Only the valid tool should be kept");
        assert_eq!(tools[0].name, "valid_tool");
        let desc = tools[0].description.as_ref().unwrap();
        assert!(
            desc.chars().count() <= 512,
            "Description should be capped at 512 characters"
        );
        assert!(
            !desc.contains('\x1b') && !desc.contains('\x00'),
            "Control characters should be stripped"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn test_evict_kills_grandchild_process_group() {
        let script = r#"
import sys, json, subprocess

grandchild = None
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    req = json.loads(line)
    m, rid = req.get("method", ""), req.get("id")
    if m == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": "2024-11-05"}}), flush=True)
    elif m == "tools/call":
        if grandchild is None:
            grandchild = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(60)"])
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"grandchild_pid": grandchild.pid}}), flush=True)
"#;
        let script_path = std::env::temp_dir().join("mcp_pgid_grandchild_test.py");
        std::fs::write(&script_path, script).unwrap();

        let adapter = StdioChildAdapter::default();
        let cmd = "python3".to_string();
        let args = vec![script_path.to_string_lossy().to_string()];
        let tool = ToolNode {
            id: "pgid_tool".into(),
            path: vec![],
            name: "pgid_tool".into(),
            summary: String::new(),
            tags: vec![],
            aliases: vec![],
            backend_ref: BackendRef::Stdio {
                command: cmd.clone(),
                args: args.clone(),
                env: vec![],
            },
            risk_level: RiskLevel::Readonly,
            version: "1".into(),
            schema_hash: String::new(),
            input_schema: json!({ "type": "object" }),
            remote_name: None,
            max_output_bytes: None,
        };

        let res = adapter.execute(&tool, &json!({})).await.unwrap();
        let gpid = res["grandchild_pid"].as_i64().unwrap() as i32;
        assert!(gpid > 1);

        extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        assert_eq!(
            unsafe { kill(gpid, 0) },
            0,
            "grandchild should be alive before eviction"
        );

        adapter.evict(&(cmd, args, vec![])).await;

        let mut gone = false;
        for _ in 0..40 {
            if unsafe { kill(gpid, 0) } != 0 {
                gone = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        let _ = std::fs::remove_file(&script_path);
        assert!(
            gone,
            "grandchild process {gpid} must be terminated when worker is evicted"
        );
    }
}
