# Real MCP Server End-to-End Evaluation Report

## 1. Executive Summary

We integrated and evaluated a **real, production-grade MCP server** (`@modelcontextprotocol/server-filesystem`, the official Anthropic/Model Context Protocol reference implementation) hooked directly into our **Rust Edge MCP Proxy**.

* **Model In-the-Loop:** `gemma4:12b` via local Ollama.
* **Underlying Real MCP Server:** Node.js `@modelcontextprotocol/server-filesystem` spawned as an isolated child process over `stdio`.
* **Total Tools in Registry Graph:** 1,000 tools.
* **Tools Exposed to Model:** Exactly **2 tools** (`search_tool` and `execute_tool`).
* **Telemetry & Observability:** Live streaming into local Langfuse server at `http://localhost:3001`.

---

## 2. End-to-End Execution Trace

The model was given a real-world task:
> *"Please inspect this repository by searching for a file listing tool to list files in `/path/to/mcp-infundo`, and then search for a file reading tool to inspect `/path/to/mcp-infundo/Cargo.toml`."*

| Turn | Agent Action | Generated Request | Execution Details | Rust Proxy Latency | Real MCP Server Output |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Turn 1** | `search_tool` | `{"query": "list files in a directory"}` | Discovered `filesystem_list_v1` from 1,000 tool graph | **0.156 ms** | Returned compact schema for directory listing |
| **Turn 2** | `execute_tool` | `{"tool_id": "filesystem_list_v1", "params": {"path": "/path/to/mcp-infundo"}}` | Rust spawned real `mcp-server-filesystem`, sent `initialize` + `tools/call list_directory` | **93.83 ms** (process startup + I/O) | **Real file listing returned**: `benches/`, `crates/`, `tools/`, `Cargo.toml` |
| **Turn 3** | `search_tool` | `{"query": "read file content"}` | Discovered `filesystem_read_v1` from 1,000 tool graph | **0.238 ms** | Returned compact schema for file reading |
| **Turn 4** | `execute_tool` | `{"tool_id": "filesystem_read_v1", "params": {"path": "/path/to/mcp-infundo/Cargo.toml"}}` | Rust dispatched `read_text_file` to real Node.js MCP child process | **94.90 ms** | **Real Cargo.toml text returned**: `[workspace]\nmembers = [...]` |
| **Turn 5** | Final Reasoning | Emits summary of workspace structure and `Cargo.toml` configuration | Model autonomously declares: `WORKFLOW_COMPLETE:` | N/A | **Pipeline Completed 100% Successfully** |

---

## 3. Key Technical Takeaways

1. **True Interoperability with Official MCP Servers:**
   The Rust proxy is not just a simulator; it implements the actual MCP JSON-RPC protocol over `stdio` via [crates/mcp-dispatch/src/stdio_child.rs](../../crates/mcp-dispatch/src/stdio_child.rs). Any official Node.js, Python (`uvx`), Docker, or binary MCP server can be registered as a backend.

2. **Context Window Savings Preserved in Production:**
   Instead of injecting all 14 verbose JSON schemas of the filesystem server (and the other 986 tools) into the prompt (~160,000 tokens), the model only held **~200 tokens**. Yet, it successfully discovered, parameterized, and executed the real underlying Node.js tool.

3. **Telemetry in Langfuse:**
   The full trace with prompts, real outputs, and exact token counts is live in your Langfuse dashboard under trace ID `real_mcp_workflow_1793708045`:
   👉 **[http://localhost:3001/project/cmw040dcn0006cbjebqt8ypak/traces/real_mcp_workflow_1793708045](http://localhost:3001/project/cmw040dcn0006cbjebqt8ypak/traces/real_mcp_workflow_1793708045)**
