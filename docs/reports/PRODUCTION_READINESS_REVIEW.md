# Production Readiness Review: Edge MCP Proxy

**Date:** 2026-11-03
**Scope:** Rust workspace in `crates/` (`mcp-core`, `mcp-registry`, `mcp-policy`, `mcp-dispatch`, `mcp-server`), about 1,467 lines of source.
**Verdict:** **Not production ready.** This is a solid early prototype, roughly Phase 2–3 of [mcp_proxy_plan.md](../mcp_proxy_plan.md).

## 1. What was checked

| Check | Result |
| --- | --- |
| `cargo build` | Pass |
| `cargo test --workspace` | Pass (limited coverage, about 6 test files) |
| `cargo clippy --workspace --all-targets` | Clean |
| Manual review of dispatch, policy, handler, stdio transport and `main.rs` | Findings below |
| Benchmarks and Python tooling | Not run |

## 2. Blockers

### B1. Child processes can leak
- `crates/mcp-dispatch/src/stdio_child.rs` spawns a new process for every call.
- `child.kill()` only runs after a successful response. Any early `?` return, or the 30s timeout in `dispatcher.rs` dropping the future, skips it.
- `kill_on_drop(true)` is not set, so zombie and orphan processes are possible.
- Spawning per call is slow. The plan calls for a pool with lazy spawn and idle reaping.

### B2. Fragile child protocol handling
- Reads exactly one line per response and ignores the content of the `initialize` response.
- Does not match response ids, and does not handle notifications or log lines sent before the response.
- Does not check that the child accepted the protocol version.
- Child output has no size limit, so a huge line can exhaust memory.
- stderr is discarded (`Stdio::null()`), which makes failures hard to debug.

### B3. Permissive security defaults
- `PolicyEngine::default()` sets `max_risk_level = StateChanging`, no allowlist and an empty denylist.
- Manifest-defined `command`, `args` and `env` are executed as-is. Anyone who can edit a manifest gets arbitrary command execution.
- Planned but missing: rate limits, scopes, secret redaction.

### B4. Configuration and startup
- `main.rs` loads manifests from relative paths (`benches/data/...`), so behaviour depends on the working directory.
- It silently falls back to seeded stub tools.
- It panics with `.expect()` on bad manifests.
- There is no config file, env vars or CLI flags, and no hot reload.

### B5. Incomplete backends and resilience
- Only `InternalStub` and `Stdio` backends exist. Anything else returns `UnsupportedBackend`.
- No retries, circuit breaker, cancellation or concurrency limits.

### B6. MCP spec compliance
- The JSON-RPC layer is hand-rolled rather than using `rmcp`.
- No handling for `notifications/initialized` or `ping`, and no version negotiation.
- `execute_tool` failures return JSON-RPC errors instead of `isError` tool results.
- Requests are handled sequentially, so one slow tool blocks everything.
- Notifications (requests without an id) receive a response when they shouldn't.

## 3. Minor issues

- `truncate_json` has no secret redaction or pagination cursor. Objects and other types lose their data and get only a generic message.
- Raw request lines are logged at `debug` level and may contain secrets.
- `search_tool` `limit` has no upper cap.
- The backend tool name uses `aliases.first()`, an implicit convention that could pick the wrong name.
- No `.git`, CI, README or LICENSE file, and no release profile tuning.
- `target/` and `__pycache__/` are in the tree with no `.gitignore`.
- No fuzz, property, load or real-child integration tests.

## 4. Recommended order of fixes

1. **B1 and B2:** add `kill_on_drop(true)`, bound the reads, match responses by id and capture stderr.
2. **B6 (partial):** return `isError` results, handle notifications correctly, and handle requests concurrently.
3. **B3:** default-deny allowlist, command allowlist for stdio backends, and secret redaction.
4. **B4:** real config with fail-fast validation and no stub fallback.
5. **B1 and B5:** persistent backend pool with idle reaping, timeouts, retries and a circuit breaker.
6. Add integration tests with a real child, property tests for output budgets, CI and a `.gitignore`.

## 5. Exit criteria for "production ready"

- [ ] No leaked processes under timeout, cancel or crash (tested).
- [ ] The server passes MCP Inspector conformance and works with at least 2 real clients.
- [ ] Default policy is deny-by-default, with auditable allowlists.
- [ ] Config is validated at startup, and failures are explicit.
- [ ] Output budgets and redaction are covered by property tests.
- [ ] CI runs build, test, clippy and fmt on every change.
- [ ] Benchmarked SLOs are recorded and met.
