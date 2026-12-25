#[cfg(test)]
mod tests {
    use crate::{run_transport, Handler, JsonRpcRequest};
    use serde_json::json;
    use std::io::Cursor;
    use std::sync::Arc;
    use tokio::io::AsyncBufReadExt;
    use tokio::sync::RwLock;

    use mcp_core::{BackendRef, RiskLevel, ToolNode};
    use mcp_dispatch::Dispatcher;
    use mcp_policy::PolicyEngine;
    use mcp_registry::Registry;

    fn setup_handler() -> Handler {
        let mut registry = Registry::new();
        registry
            .register(ToolNode {
                id: "calc_add".to_string(),
                path: vec!["math".into(), "add".into()],
                name: "calc_add".to_string(),
                summary: "Adds two numbers".to_string(),
                tags: vec!["math".into(), "arithmetic".into()],
                aliases: vec!["add".into()],
                backend_ref: BackendRef::InternalStub,
                risk_level: RiskLevel::Safe,
                version: "1.0.0".to_string(),
                schema_hash: "".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "a": { "type": "number" },
                        "b": { "type": "number" }
                    },
                    "required": ["a", "b"]
                }),
                remote_name: None,
                max_output_bytes: None,
            })
            .unwrap();

        let reg_arc = Arc::new(RwLock::new(registry));
        let dispatcher = Arc::new(Dispatcher::new(PolicyEngine::default()));
        Handler::new(reg_arc, dispatcher)
    }

    #[tokio::test]
    async fn test_tools_list_exposes_only_two_tools() {
        let handler = setup_handler();
        let req = JsonRpcRequest {
            jsonrpc: "2.0".into(),
            id: Some(json!(1)),
            method: "tools/list".into(),
            params: json!({}),
        };

        let res = handler.handle_request(req).await;
        assert!(res.error.is_none());
        let tools = res.result.unwrap()["tools"].as_array().unwrap().clone();
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0]["name"], "search_tool");
        assert_eq!(tools[1]["name"], "execute_tool");
    }

    #[tokio::test]
    async fn test_search_and_execute_flow() {
        let handler = setup_handler();

        // 1. Search tool
        let search_req = JsonRpcRequest {
            jsonrpc: "2.0".into(),
            id: Some(json!(2)),
            method: "tools/call".into(),
            params: json!({
                "name": "search_tool",
                "arguments": { "query": "add math" }
            }),
        };
        let search_res = handler.handle_request(search_req).await;
        assert!(search_res.error.is_none());

        // 2. Execute tool
        let exec_req = JsonRpcRequest {
            jsonrpc: "2.0".into(),
            id: Some(json!(3)),
            method: "tools/call".into(),
            params: json!({
                "name": "execute_tool",
                "arguments": {
                    "tool_id": "calc_add",
                    "params": { "a": 5, "b": 10 }
                }
            }),
        };
        let exec_res = handler.handle_request(exec_req).await;
        assert!(exec_res.error.is_none());
        let exec_result = exec_res.result.expect("execute_tool must return result");
        let content = exec_result["content"]
            .as_array()
            .expect("content must be array");
        assert_eq!(
            content.len(),
            1,
            "execute_tool must emit a single delimited content block"
        );
        let text = content[0]["text"].as_str().unwrap();
        assert!(text.starts_with("<untrusted_tool_output tool_id=\"calc_add\">"));
        assert!(text.ends_with("</untrusted_tool_output>"));
    }

    #[tokio::test]
    async fn test_notifications_and_ping_compliance() {
        let handler = setup_handler();

        // 1. Notification: notifications/initialized (no ID)
        let notif_req = JsonRpcRequest {
            jsonrpc: "2.0".into(),
            id: None,
            method: "notifications/initialized".into(),
            params: json!({}),
        };
        let notif_res = handler.handle_request(notif_req).await;
        assert!(notif_res.id.is_none());
        assert!(notif_res.error.is_none());

        // 2. Ping request
        let ping_req = JsonRpcRequest {
            jsonrpc: "2.0".into(),
            id: Some(json!(42)),
            method: "ping".into(),
            params: json!({}),
        };
        let ping_res = handler.handle_request(ping_req).await;
        assert_eq!(ping_res.id, Some(json!(42)));
        assert!(ping_res.error.is_none());
    }

    #[tokio::test]
    async fn test_tool_failure_returns_is_error() {
        let handler = setup_handler();

        // 1. Missing tool in registry returns isError: true with closest ID suggestions
        let fail_req = JsonRpcRequest {
            jsonrpc: "2.0".into(),
            id: Some(json!(99)),
            method: "tools/call".into(),
            params: json!({
                "name": "execute_tool",
                "arguments": {
                    "tool_id": "calc_addition",
                    "params": {}
                }
            }),
        };
        let fail_res = handler.handle_request(fail_req).await;
        assert!(fail_res.error.is_none(), "Must not return protocol error");
        let result = fail_res.result.expect("Must return result object");
        assert_eq!(result["isError"], true, "Must have isError: true");
        let text = result["content"][0]["text"].as_str().unwrap();
        assert!(
            text.contains("not found in registry"),
            "Must explain tool missing"
        );
        assert!(
            text.contains("calc_add"),
            "Must suggest closest matching tool ID"
        );

        // 2. Parameter schema violation returns isError: true with field and expected type
        let schema_fail_req = JsonRpcRequest {
            jsonrpc: "2.0".into(),
            id: Some(json!(100)),
            method: "tools/call".into(),
            params: json!({
                "name": "execute_tool",
                "arguments": {
                    "tool_id": "calc_add",
                    "params": { "a": "invalid_string", "b": 10 }
                }
            }),
        };
        let schema_fail_res = handler.handle_request(schema_fail_req).await;
        assert!(schema_fail_res.error.is_none());
        let s_res = schema_fail_res.result.expect("Must return result object");
        assert_eq!(s_res["isError"], true);
        let s_text = s_res["content"][0]["text"].as_str().unwrap();
        assert!(s_text.contains("field 'a'") && s_text.contains("expected type: number"));
    }

    #[tokio::test]
    async fn test_stdio_transport_notification_and_concurrency() {
        let handler = Arc::new(setup_handler());

        // Simulate incoming transport stream:
        // Line 1: notification (must produce NO output)
        // Line 2: ping (must produce response id: 10)
        // Line 3: tools/list (must produce response id: 20)
        let input_lines = concat!(
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":10,\"method\":\"ping\",\"params\":{}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":20,\"method\":\"tools/list\",\"params\":{}}\n"
        );

        let input_cursor = Cursor::new(input_lines.as_bytes().to_vec());
        let (writer, reader) = tokio::io::duplex(4096);

        let transport_handle = tokio::spawn(async move {
            run_transport(input_cursor, writer, handler)
                .await
                .expect("Transport loop should complete cleanly");
        });

        let mut lines = tokio::io::BufReader::new(reader).lines();
        let mut received_responses = Vec::new();
        while let Ok(Some(line)) = lines.next_line().await {
            let val: serde_json::Value =
                serde_json::from_str(&line).expect("Output must be valid JSON");
            received_responses.push(val);
        }

        transport_handle.await.unwrap();

        // Exactly 2 responses (ping and tools/list), zero for notifications/initialized
        assert_eq!(received_responses.len(), 2, "Expected exactly 2 responses");
        let ids: Vec<i64> = received_responses
            .iter()
            .map(|r| r["id"].as_i64().unwrap())
            .collect();
        assert!(ids.contains(&10));
        assert!(ids.contains(&20));

        // Assert that none of the responses have id: null
        for resp in &received_responses {
            assert!(!resp["id"].is_null(), "No response should have id: null");
        }
    }
}
