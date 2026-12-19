# `mcp-infundo`: System Architecture & Developer Guide

**[← Back to README](../README.md)** • **[Benchmark Report](reports/BENCHMARK_REPORT.md)** • **[Threat Model](THREAT_MODEL.md)** • **[Readiness Audit](reports/PRODUCTION_READINESS_AUDIT.md)**

---

## 1. Architectural Overview

`mcp-infundo` is a single-binary Rust gateway designed to solve the **MCP N×M tool scaling problem**. Instead of exposing hundreds or thousands of raw tool schemas directly to the LLM client, it exposes a constant **2-tool surface** (`search_tool` and `execute_tool`, `~106 tokens` total) while managing tool discovery, schema validation, security policy enforcement, and persistent child process pooling behind the scenes.

### System Component Topology

<div align="center">
  <img src="assets/mcp-infundo-architecture.svg" alt="mcp-infundo Zero-Trust Gateway Architecture" width="100%" />
</div>

### 2-Turn Search & Execute Sequence

<div align="center">
  <img src="assets/mcp-infundo-sequence.svg" alt="mcp-infundo 2-Turn Search & Execute Lifecycle" width="100%" />
</div>

---

## 2. Crate-by-Crate Design

### 2.1 `mcp-core` ([`crates/mcp-core`](../crates/mcp-core))
Defines the shared domain types and wire-protocol primitives:
- **`ToolNode` & `BackendConfig`** ([`lib.rs`](../crates/mcp-core/src/lib.rs)): Represents a registered tool with its category path (`Vec<String>`), `RiskLevel` (`Safe`, `Readonly`, `StateChanging`, `Destructive`, `Critical`), full `input_schema`, optional SHA-256 `schema_hash`, and backend configuration (`Stdio`, `Http`, or `Stub`).
- **`read_bounded_line`** ([`io.rs`](../crates/mcp-core/src/io.rs)): A streaming line reader that caps single-line allocations at **16 MB** (`MAX_LINE_BYTES`) before `serde_json` parsing, protecting both the parent `stdin` loop and child `stdout` readers from memory-exhaustion (OOM) attacks.

### 2.2 `mcp-registry` ([`crates/mcp-registry`](../crates/mcp-registry))
Provides sub-millisecond tool discovery without external vector databases:
- **Arena Category Tree & BM25 Index** ([`index.rs`](../crates/mcp-registry/src/index.rs)):
  - Stores hierarchical categories in a flat arena `Vec<CategoryNode>` for cache-friendly traversal.
  - Builds an inverted index with **field-weighted BM25 scoring** (`id/name: 5.0×`, `aliases: 4.0×`, `tags: 3.5×`, `category_path: 2.5×`, `summary: 1.5×`).
  - Applies camelCase/snake_case token splitting and built-in **synonym expansion** (e.g., `read` $\leftrightarrow$ `get`/`cat`/`load`/`fetch`, `write` $\leftrightarrow$ `save`/`put`/`create`, `delete` $\leftrightarrow$ `rm`/`remove`).
  - Falls back to Levenshtein/token-overlap **closest tool ID suggestions** when an LLM guesses a slightly wrong tool name.
- **Compact Schema Pruner** ([`schema.rs`](../crates/mcp-registry/src/schema.rs)): Strips verbose metadata (`$schema`, `title`, `examples`, deep nested descriptions) so `search_tool` responses stay compact while retaining full parameter types and `required` arrays.
- **Manifest Verification** ([`loader.rs`](../crates/mcp-registry/src/loader.rs)): Verifies on Unix that the manifest file is not group- or world-writable (`mode & 0o022 == 0`) and verifies pinned SHA-256 `schema_hash` digests on registration.

### 2.3 `mcp-policy` ([`crates/mcp-policy`](../crates/mcp-policy))
Enforces a fail-closed security boundary on both inputs and outputs:
- **Canonical Command Allowlist** ([`engine.rs`](../crates/mcp-policy/src/engine.rs)):
  - Denies all `Stdio` commands when `MCP_ALLOWED_COMMANDS` is unset.
  - Resolves allowed binaries via `std::fs::canonicalize` and requires an exact canonical path match.
  - Unconditionally rejects shell interpreters and command wrappers (`sh`, `bash`, `zsh`, `dash`, `fish`, `cmd`, `powershell`, `pwsh`, `env`, `sudo`, `su`, `nohup`, `xargs`, `strace`, `lldb`, `gdb`) and inline-code execution flags (`-c`, `-e`, `--eval`, `--exec`).
- **Per-Tool Token-Bucket Rate Limiter** ([`rate_limit.rs`](../crates/mcp-policy/src/rate_limit.rs)): Prevents runaway agent loops from hammering a single tool (`MCP_RATE_LIMIT_PER_MIN`, default `600/min`).
- **JSON Schema Validator** ([`validator.rs`](../crates/mcp-policy/src/validator.rs)): Validates `execute_tool` arguments against the tool's full registered JSON Schema before dispatch.
- **Output Sanitization** ([`redact.rs`](../crates/mcp-policy/src/redact.rs) & [`budget.rs`](../crates/mcp-policy/src/budget.rs)):
  - Truncates oversized JSON responses to a **4 KB** context budget.
  - Recursively redacts sensitive keys (`password`, `secret`, `token`, `api_key`, `authorization`, `private_key`, etc.) and secret value patterns (`sk-...`, `ghp_...`, `AKIA...`, `Bearer ...`, `-----BEGIN ... PRIVATE KEY-----`).
  - Neutralizes closing tags and wraps every response in `<untrusted_tool_output>...</untrusted_tool_output>` delimiters.

### 2.4 `mcp-dispatch` ([`crates/mcp-dispatch`](../crates/mcp-dispatch))
Manages resilient execution across backend MCP servers:
- **Persistent `StdioChildAdapter` Pool** ([`stdio_child.rs`](../crates/mcp-dispatch/src/stdio_child.rs)):
  - Keyed by `(command, args, env)`. Spawns the child MCP server once, completes the MCP `initialize` / `notifications/initialized` handshake, and reuses the warm process across subsequent calls (`0.275 ms` p50 vs `79.26 ms` cold spawn).
  - Spawns children with `env_clear()` (passing only safe system variables `PATH`, `HOME`, `USER`, `LANG`, `LC_ALL`, `TERM`, `TMPDIR`, `NODE_PATH` plus explicit manifest `env`), isolated Unix process groups (`process_group(0)`), and `kill_on_drop(true)`.
  - Continuously drains child `stderr` in a background task to prevent OS pipe-buffer deadlocks and demultiplexes `stdout` responses by JSON-RPC `id`.
- **Concurrency, Retries & Circuit Breaker** ([`dispatcher.rs`](../crates/mcp-dispatch/src/dispatcher.rs) & [`breaker.rs`](../crates/mcp-dispatch/src/breaker.rs)):
  - Bounds concurrent backend calls with a `tokio::sync::Semaphore` (`MCP_MAX_CONCURRENCY`).
  - Retries transient failures **only** for idempotent tools (`RiskLevel::Safe` and `RiskLevel::Readonly`).
  - Opens a per-backend `CircuitBreaker` after 5 consecutive failures (`30s` cooldown) to prevent cascading latency stalls.

### 2.5 `mcp-server` ([`crates/mcp-server`](../crates/mcp-server))
Implements the MCP `2024-11-05` server over `stdio`:
- **Concurrent Transport** ([`stdio.rs`](../crates/mcp-server/src/stdio.rs)): Processes up to 64 in-flight requests concurrently while suppressing responses to JSON-RPC notifications (`request.id.is_none()`).
- **Spec-Compliant Error Handling** ([`handler.rs`](../crates/mcp-server/src/handler.rs)): Returns tool-level validation, policy, or backend failures inside `CallToolResult { is_error: Some(true), content: [...] }` so LLM clients can self-correct rather than aborting the transport session.

---

## 3. Tool Manifest Format

Tools are registered via a JSON manifest file passed in `MCP_MANIFEST_PATH` (permissions must be `0644` or `0600` on Unix):

```json
[
  {
    "id": "read_file",
    "name": "read_file",
    "category_path": ["filesystem", "read"],
    "summary": "Read the complete contents of a file from the file system.",
    "tags": ["filesystem", "file", "read", "io"],
    "aliases": ["read_text_file", "cat_file"],
    "input_schema": {
      "type": "object",
      "properties": {
        "path": { "type": "string", "description": "Path to the file to read" }
      },
      "required": ["path"]
    },
    "risk_level": "readonly",
    "backend": {
      "type": "stdio",
      "command": "/usr/bin/node",
      "args": [
        "/usr/local/lib/node_modules/@modelcontextprotocol/server-filesystem/dist/index.js",
        "/workspace/allowed_dir"
      ],
      "env": {}
    },
    "version": "1.0.0",
    "schema_hash": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
  }
]
```

---

## 4. Dynamic Child Server Discovery & Probing

In addition to static JSON manifests, `mcp-infundo` supports dynamic runtime tool discovery across child MCP servers defined via `MCP_CONFIG_PATH`.

### 4.1 Discovery Architecture (`DiscoveryManager`)

Dynamic discovery is managed by `DiscoveryManager` ([`discovery.rs`](../crates/mcp-server/src/discovery.rs)):
1. **Single-Flight Serialization:** A tokio mutex ensures overlapping reload triggers (e.g. rapid file edits and SIGHUP signals) serialize cleanly without duplicate process spawns.
2. **Pre-Probe Policy Validation:** Every child server definition is validated against `PolicyEngine::validate_server_config` before any process is spawned. Prohibited commands (e.g., shells `bash`, `sh`, `powershell`) and inline execution flags (`-c`, `--eval`) are rejected immediately.
3. **Concurrent Probing with Failure Isolation:** Downstream child servers are probed concurrently. Each probe runs through:
   - JSON-RPC `initialize` (`protocolVersion: 2024-11-05`)
   - `notifications/initialized`
   - Paginated `tools/list` (supporting `nextCursor` up to 10 pages, capped at 200 tools per server)
   If one child server times out (`MCP_PROBE_TIMEOUT_MS`, default 10s) or crashes, the error is isolated and logged as a warning; healthy child servers continue probing unaffected.
4. **Warm Connection Pool Retention:** Child processes initialized during probing remain alive inside `StdioChildAdapter`'s connection pool. Subsequent `execute_tool` calls by an LLM dispatch directly to the already-running, warm process (`0.28 ms` dispatch vs `79 ms` cold spawn).
5. **Tool Transformation & Namespacing:** Discovered tools are namespaced as `<server_id>:<tool_name>` (e.g., `sqlite:query_db`). The tool's original unadorned name is stored in `remote_name` and used exclusively for downstream dispatch, avoiding collisions across child servers.
6. **Zero-Trust Risk Tiering:** Discovered tools default to `RiskLevel::StateChanging` (fail-closed). Untrusted child annotations (`readOnlyHint`) are ignored unless the operator explicitly sets `trust_annotations: true` in server config. Risk can also be lowered via `default_risk_level` or granular `risk_overrides`.
7. **Schema Change Quarantine:** On reload, existing tools are checked for `schema_hash` mutations. If a downstream server alters an existing tool schema, the new definition is quarantined and the previous definition is preserved, preventing prompt injection or rug-pull attacks unless explicitly permitted via `MCP_ACCEPT_SCHEMA_CHANGES=1`.
8. **Off-Lock Atomic Indexing:** The updated `Registry` (containing baseline manifest tools plus discovered tools) is built completely in background memory using `Registry::from_tools`. Once constructed, the `RwLock<Registry>` pointer is swapped in nanoseconds, guaranteeing zero read query contention and preserving retrieval latency budgets (`p50 <= 0.5 ms`).
9. **Child Eviction:** When a server is removed from the configuration file or its executable/args change, `Dispatcher::evict_server` cleanly terminates old child processes with `kill_on_drop(true)`.

### 4.2 Reload Triggers & Meta-Tool Policy

To preserve the fundamental 2-tool product thesis (`~106 tokens` in LLM prompts) and avoid prompt-injection risks from model-triggered re-indexing:
- **Default Triggers (No prompt token overhead):**
  - **Config Watcher:** A background tokio task polls the configuration file's modification timestamp (`mtime`) every 2 seconds with a 200ms debounce.
  - **Unix SIGHUP:** Sending `kill -HUP <pid>` triggers an immediate refresh.
- **Opt-In `refresh_tools` Meta-Tool:**
  - Setting `MCP_EXPOSE_REFRESH_TOOL=1` exposes `refresh_tools` as a 3rd tool in `tools/list` (costing ~50 additional tokens), allowing explicit model or operator invocation.

