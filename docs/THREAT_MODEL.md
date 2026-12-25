# Threat Model: Edge MCP Proxy

**Date:** 2026-11-03  
**Scope:** `mcp-core`, `mcp-registry`, `mcp-policy`, `mcp-dispatch`, `mcp-server`

---

## 1. Trust Boundary Declaration

- **Trusted (after startup verification):**
  - The host operating system, kernel, and effective user UID running `mcp-server`.
  - The tool manifest file pointed to by `MCP_MANIFEST_PATH`, **provided** it passes Unix file-mode verification (not writable by group or others, `mode & 0o022 == 0`) and SHA-256 `schema_hash` verification at load time.
  - Operator-supplied environment variables (`MCP_MANIFEST_PATH`, `MCP_ALLOWED_COMMANDS`, `MCP_MAX_RISK_LEVEL`, `MCP_MAX_CONCURRENCY`, `MCP_RATE_LIMIT_PER_MIN`).
- **Untrusted:**
  - All LLM/client JSON-RPC requests (`search_tool` queries, `execute_tool` tool IDs, and parameter payloads).
  - All data, stdout/stderr streams, and error messages returned by child MCP backend servers.

---

## 2. Threat Actors & Assets at Risk

| Actor | Capability | Assets at Risk | Mitigations Implemented | Residual Risk / Open Items |
| :--- | :--- | :--- | :--- | :--- |
| **A1. Malicious or Confused Model** | Chooses arbitrary `tool_id`s and JSON parameter payloads; can issue rapid tool call bursts. | Local files, network endpoints, state-changing or destructive tools, CPU/memory exhaustion. | 1. Default max risk level is `Readonly` ([`PolicyEngine::default`](../crates/mcp-policy/src/engine.rs)).<br>2. Fail-closed JSON Schema validation ([`validate_params`](../crates/mcp-policy/src/validator.rs)).<br>3. Per-tool token-bucket rate limiter ([`RateLimiter`](../crates/mcp-policy/src/rate_limit.rs)).<br>4. Global concurrency semaphore ([`Dispatcher`](../crates/mcp-dispatch/src/dispatcher.rs)). | Semantic misuse within allowed readonly parameters (e.g., reading an allowed but sensitive file path). Mitigated by backend-level directory scoping. |
| **A2. Malicious Tool Output (Indirect Prompt Injection)** | External content read by a tool attempts to inject instructions into the model's context or leak credentials. | Model behavior, subsequent tool calls, secret exfiltration. | 1. Recursive key-name and value-pattern secret redaction (`sk-`, `ghp_`, `AKIA`, `Bearer`, PEM keys) in [`redact_secrets`](../crates/mcp-policy/src/redact.rs).<br>2. Output wrapped in `<untrusted_tool_output>` tags with closing-tag breakout neutralization ([`wrap_untrusted_output`](../crates/mcp-policy/src/redact.rs)).<br>3. Hard 4 KB context budget truncation ([`truncate_json`](../crates/mcp-policy/src/budget.rs)). | Delimiters reduce but cannot mathematically eliminate LLM obedience to adversarial text inside data blocks without a dual-LLM privilege separation architecture. |
| **A3. Manifest Author / Tampering** | Edits manifest `command`, `args`, `env`, or `input_schema`. | Arbitrary host command execution, schema poisoning. | 1. Startup refuses group/world-writable manifests on Unix ([`check_manifest_permissions`](../crates/mcp-registry/src/loader.rs)); on Windows/non-Unix, permission checks are not enforced automatically and a startup warning is logged.<br>2. SHA-256 `schema_hash` verification on registration ([`Registry::register`](../crates/mcp-registry/src/registry.rs)).<br>3. Default-deny `MCP_ALLOWED_COMMANDS` resolved to canonical absolute paths; shell/wrapper blocklist (`sh`, `bash`, `env`, `sudo`, etc.) and inline-code flag blocklist (`-c`, `-e`, `--eval`) ([`PolicyEngine`](../crates/mcp-policy/src/engine.rs)). | If an attacker has write access as the same UID to both the manifest and environment variables, host code execution is already within their privilege boundary. On Windows, operators must restrict manifest/config ACLs manually. |
| **A4. Local User or Process** | Sends oversized frames or malformed JSON-RPC over stdio; inspects child environment. | Proxy memory (OOM/DoS), leaked host environment variables. | 1. 16 MB bounded line reader on both client stdin and child stdout ([`read_bounded_line`](../crates/mcp-core/src/io.rs)).<br>2. Child processes spawn with `env_clear()`, passing only safe system variables (`PATH`, `HOME`, `LANG`, etc.) plus explicit manifest `env` entries ([`StdioChildAdapter`](../crates/mcp-dispatch/src/stdio_child.rs)). | Local processes running under the same UID can `ptrace` or signal the process unless OS-level mandatory access control (AppArmor/SELinux) is applied. |
| **A5. Compromised or Hung Backend Server** | Writes infinite single-line output, floods stderr, hangs indefinitely, or crashes repeatedly. | Memory exhaustion, pipe deadlock, cascading latency stall, orphan processes. | 1. Background stderr drain + 16 MB bounded stdout line reader.<br>2. 30s execution timeout + `kill_on_drop(true)` + isolated Unix process group (`process_group(0)`).<br>3. Per-backend circuit breaker ([`CircuitBreaker`](../crates/mcp-dispatch/src/breaker.rs)) opens after consecutive failures. | No OS-level filesystem/network namespace sandbox (`bwrap`/containers) is enforced by default; backends rely on their own binary arguments (e.g., allowed directory roots). |

---

## 3. Audit Logging & Observability Guarantees

- Every tool dispatch emits a structured `mcp_audit` log event on `stderr` containing `tool_id`, `risk`, `decision` (`allowed`/`denied`), `duration_ms`, and `outcome` (`success`, `policy_blocked`, `backend_error`).
- Raw tool arguments and raw tool outputs are **never** logged at default (`INFO`) log levels.
