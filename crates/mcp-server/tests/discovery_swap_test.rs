use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

use mcp_core::RiskLevel;
use mcp_registry::Registry;

mod common;

#[tokio::test]
async fn test_search_latency_budget_during_swap() {
    let mut reg = Registry::new();
    for i in 0..100 {
        let node = mcp_core::ToolNode {
            id: format!("tool_{}", i),
            path: vec!["benchmark".into()],
            name: format!("tool_{}", i),
            summary: format!(
                "Performs benchmark operation number {} with data processing",
                i
            ),
            tags: vec!["benchmark".into(), "data".into()],
            aliases: vec![format!("op_{}", i)],
            backend_ref: mcp_core::BackendRef::InternalStub,
            risk_level: RiskLevel::Safe,
            version: "1.0.0".into(),
            schema_hash: String::new(),
            input_schema: json!({"type": "object"}),
            remote_name: None,
            max_output_bytes: None,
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
                summary: format!(
                    "Performs benchmark operation number {} with data processing",
                    i
                ),
                tags: vec!["benchmark".into(), "data".into()],
                aliases: vec![format!("op_{}", i)],
                backend_ref: mcp_core::BackendRef::InternalStub,
                risk_level: RiskLevel::Safe,
                version: "1.0.0".into(),
                schema_hash: String::new(),
                input_schema: json!({"type": "object"}),
                remote_name: None,
                max_output_bytes: None,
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
    assert!(
        p50_ms <= 0.5,
        "Search p50 latency must be <= 0.5ms (budget preserved)"
    );
}
