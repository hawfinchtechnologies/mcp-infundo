#[cfg(test)]
mod tests {
    use crate::stdio_child::read_bounded_line;
    use crate::BackendAdapter;
    use crate::StdioChildAdapter;
    use mcp_core::{BackendRef, RiskLevel, ToolNode};
    use serde_json::json;
    use std::io::Cursor;

    #[tokio::test]
    async fn test_read_bounded_line_normal() {
        let data = b"line 1\nline 2\r\nline 3";
        let mut cursor = Cursor::new(data);

        assert_eq!(
            read_bounded_line(&mut cursor, 1024).await.unwrap(),
            Some("line 1".into())
        );
        assert_eq!(
            read_bounded_line(&mut cursor, 1024).await.unwrap(),
            Some("line 2".into())
        );
        assert_eq!(
            read_bounded_line(&mut cursor, 1024).await.unwrap(),
            Some("line 3".into())
        );
        assert_eq!(read_bounded_line(&mut cursor, 1024).await.unwrap(), None);
    }

    #[tokio::test]
    async fn test_read_bounded_line_overflow_protection() {
        let large_data = vec![b'a'; 100];
        let mut cursor = Cursor::new(large_data);

        let res = read_bounded_line(&mut cursor, 50).await;
        assert!(res.is_err());
        assert!(res.unwrap_err().to_string().contains("exceeds limit"));
    }

    #[tokio::test]
    async fn test_real_child_process_execution_and_cleanup() {
        let script = r#"
import sys, json, os

print("LOG: Child starting...", flush=True)
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    req = json.loads(line)
    method = req.get("method", "")
    req_id = req.get("id")
    if method == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": req_id, "result": {"protocolVersion": "2024-11-05"}}), flush=True)
    elif method == "tools/call":
        res = {"content": [{"type": "text", "text": "hello from real child"}], "pid": os.getpid()}
        print(json.dumps({"jsonrpc": "2.0", "id": req_id, "result": res}), flush=True)
"#;

        let tool = ToolNode {
            id: "test_python_mcp".to_string(),
            path: vec!["test".into()],
            name: "test_python_mcp".to_string(),
            summary: "Integration test mock child".to_string(),
            tags: vec![],
            aliases: vec![],
            backend_ref: BackendRef::Stdio {
                command: "python3".to_string(),
                args: vec!["-c".to_string(), script.to_string()],
                env: vec![],
            },
            risk_level: RiskLevel::Readonly,
            version: "1.0.0".to_string(),
            schema_hash: "".to_string(),
            input_schema: json!({ "type": "object" }),
            remote_name: None,
        };

        let adapter = StdioChildAdapter::default();
        let res1 = adapter
            .execute(&tool, &json!({}))
            .await
            .expect("Call 1 should succeed");
        let res2 = adapter
            .execute(&tool, &json!({}))
            .await
            .expect("Call 2 should reuse pooled child");

        assert_eq!(res1["content"][0]["text"], "hello from real child");
        assert_eq!(
            res1["pid"], res2["pid"],
            "Pooled adapter must reuse same child PID across calls"
        );

        let pid = res1["pid"].as_u64().unwrap() as u32;
        assert!(std::path::Path::new(&format!("/proc/{}", pid)).exists());

        adapter.shutdown().await;
        tokio::time::sleep(tokio::time::Duration::from_millis(30)).await;
        assert!(
            !std::path::Path::new(&format!("/proc/{}", pid)).exists(),
            "Shutdown must reap pooled child"
        );
    }

    #[tokio::test]
    async fn test_child_kill_on_drop_guarantee() {
        let mut cmd = tokio::process::Command::new("python3");
        cmd.args(["-c", "import time; time.sleep(60)"]);
        cmd.kill_on_drop(true);

        let child = cmd.spawn().expect("Should spawn child");
        let pid = child.id().expect("Child must have PID");

        let proc_path = format!("/proc/{}", pid);
        assert!(
            std::path::Path::new(&proc_path).exists(),
            "Process should be alive initially"
        );

        drop(child);
        tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;
        assert!(
            !std::path::Path::new(&proc_path).exists(),
            "Process must be terminated upon drop"
        );
    }
}

#[cfg(test)]
mod dispatcher_tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use crate::{BackendAdapter, CircuitBreaker, DispatchError, Dispatcher, StdioChildAdapter};
    use async_trait::async_trait;
    use mcp_core::{BackendRef, RiskLevel, ToolNode};
    use mcp_policy::PolicyEngine;
    use serde_json::{json, Value};

    fn slow_stdio_tool() -> ToolNode {
        let script = r#"
import sys, json, time
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    req = json.loads(line)
    m = req.get("method", "")
    rid = req.get("id")
    if m == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": "2024-11-05"}}), flush=True)
    elif m == "tools/call":
        time.sleep(0.3)
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"content": []}}), flush=True)
"#;
        let script_path = std::env::temp_dir().join("mcp_slow_child.py");
        std::fs::write(&script_path, script).unwrap();
        ToolNode {
            id: "slow".into(),
            path: vec![],
            name: "slow".into(),
            summary: String::new(),
            tags: vec![],
            aliases: vec![],
            backend_ref: BackendRef::Stdio {
                command: "python3".into(),
                args: vec![script_path.to_string_lossy().to_string()],
                env: vec![],
            },
            risk_level: RiskLevel::Readonly,
            version: "1".into(),
            schema_hash: String::new(),
            input_schema: json!({ "type": "object" }),
            remote_name: None,
        }
    }

    #[tokio::test]
    async fn test_dispatch_denied_without_allowlist() {
        let policy = PolicyEngine {
            allowed_commands: None,
            ..Default::default()
        };
        let d = Dispatcher::new(policy);
        let res = d.dispatch(&slow_stdio_tool(), &json!({})).await;
        assert!(
            res.is_err(),
            "stdio backends must be refused without an allowlist"
        );
    }

    #[tokio::test]
    async fn test_concurrency_cap_serializes_executions() {
        let policy = PolicyEngine::default().with_allowed_commands(["python3"]);
        let d = Arc::new(Dispatcher::new(policy).with_max_concurrency(1));
        let tool = Arc::new(slow_stdio_tool());

        let start = Instant::now();
        let handles: Vec<_> = (0..3)
            .map(|_| {
                let (d, t) = (Arc::clone(&d), Arc::clone(&tool));
                tokio::spawn(async move { d.dispatch(&t, &json!({})).await })
            })
            .collect();
        for h in handles {
            h.await.unwrap().expect("dispatch should succeed");
        }
        let elapsed = start.elapsed();
        d.shutdown().await;
        assert!(
            elapsed >= Duration::from_millis(900),
            "cap of 1 must serialize three 300ms calls, took {:?}",
            elapsed
        );
    }

    struct FlakyAdapter {
        calls: AtomicUsize,
        fail_until: usize,
    }

    #[async_trait]
    impl BackendAdapter for FlakyAdapter {
        async fn execute(&self, tool: &ToolNode, _params: &Value) -> Result<Value, DispatchError> {
            let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
            if n <= self.fail_until {
                Err(DispatchError::ExecutionFailed(
                    tool.id.clone(),
                    format!("simulated failure #{}", n),
                ))
            } else {
                Ok(json!({"ok": true, "attempts": n}))
            }
        }
    }

    #[tokio::test]
    async fn test_idempotent_retry_and_circuit_breaker() {
        let mut policy = PolicyEngine::default().with_allowed_commands(["python3"]);
        policy.max_risk_level = RiskLevel::StateChanging;

        let mut ro_tool = slow_stdio_tool();
        ro_tool.risk_level = RiskLevel::Readonly;

        // 1. Idempotent tool fails once then succeeds on retry #2
        let flaky = Arc::new(FlakyAdapter {
            calls: AtomicUsize::new(0),
            fail_until: 1,
        });
        let d = Dispatcher::new(policy.clone()).with_stdio_adapter(flaky.clone());
        let ok_res = d
            .dispatch(&ro_tool, &json!({}))
            .await
            .expect("Readonly tool should retry and succeed");
        assert_eq!(ok_res.data["attempts"], 2);

        // 2. StateChanging tool must NEVER auto-retry; 2 consecutive failures open a threshold-2 breaker
        let mut sc_tool = slow_stdio_tool();
        sc_tool.id = "state_changing_op".into();
        sc_tool.risk_level = RiskLevel::StateChanging;

        let always_fail = Arc::new(FlakyAdapter {
            calls: AtomicUsize::new(0),
            fail_until: 99,
        });
        let breaker = CircuitBreaker::new(2, Duration::from_millis(80));
        let d_sc = Dispatcher::new(policy)
            .with_stdio_adapter(always_fail.clone())
            .with_breaker(breaker);

        assert!(d_sc.dispatch(&sc_tool, &json!({})).await.is_err());
        assert_eq!(
            always_fail.calls.load(Ordering::SeqCst),
            1,
            "StateChanging must not retry"
        );

        assert!(d_sc.dispatch(&sc_tool, &json!({})).await.is_err());
        assert_eq!(always_fail.calls.load(Ordering::SeqCst), 2);

        // 3rd call is rejected immediately by open circuit breaker without invoking adapter
        let third = d_sc.dispatch(&sc_tool, &json!({})).await;
        assert!(matches!(third, Err(DispatchError::CircuitOpen(_))));
        assert_eq!(always_fail.calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn test_background_idle_reaper_and_timeout_eviction() {
        let mut policy = PolicyEngine::default().with_allowed_commands(["python3"]);
        policy.max_risk_level = RiskLevel::Readonly;

        // 1. Timeout eviction: slow tool (300ms) with 80ms dispatcher timeout must evict and kill the hung worker
        let d = Dispatcher::new(policy).with_timeout(Duration::from_millis(80));
        let tool = slow_stdio_tool();
        let res = d.dispatch(&tool, &json!({})).await;
        assert!(matches!(res, Err(DispatchError::Timeout(_, _))));
        assert!(
            d.stdio_pool().active_pids().await.is_empty(),
            "Timed-out worker must be evicted and terminated immediately"
        );

        // 2. Background idle reaper: worker idle beyond threshold is reaped automatically
        let short_idle_adapter = Arc::new(StdioChildAdapter::new(Duration::from_millis(80)));
        short_idle_adapter.spawn_idle_reaper(Duration::from_millis(30));
        let fast_script = r#"
import sys, json
for line in sys.stdin:
    line = line.strip()
    if not line: continue
    req = json.loads(line)
    rid = req.get("id")
    if req.get("method") == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": "2024-11-05"}}), flush=True)
    elif req.get("method") == "tools/call":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"ok": True}}), flush=True)
"#;
        let fast_path = std::env::temp_dir().join("mcp_fast_idle_child.py");
        std::fs::write(&fast_path, fast_script).unwrap();
        let fast_tool = ToolNode {
            id: "fast_idle".into(),
            path: vec![],
            name: "fast_idle".into(),
            summary: String::new(),
            tags: vec![],
            aliases: vec![],
            backend_ref: BackendRef::Stdio {
                command: "python3".into(),
                args: vec![fast_path.to_string_lossy().to_string()],
                env: vec![],
            },
            risk_level: RiskLevel::Readonly,
            version: "1".into(),
            schema_hash: String::new(),
            input_schema: json!({ "type": "object" }),
            remote_name: None,
        };
        short_idle_adapter
            .execute(&fast_tool, &json!({}))
            .await
            .unwrap();
        assert_eq!(short_idle_adapter.active_pids().await.len(), 1);
        tokio::time::sleep(Duration::from_millis(160)).await;
        assert!(
            short_idle_adapter.active_pids().await.is_empty(),
            "Background idle reaper must reap idle child workers"
        );
    }
}
