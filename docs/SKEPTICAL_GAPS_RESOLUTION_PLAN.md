# Resolving the Skeptical Gaps: Plan

**Date:** 2026-11-03
**Purpose:** Turn the six weak points in the current evidence and design into concrete, measurable work.
**Inputs:** [PRODUCTION_READINESS_REVIEW.md](reports/PRODUCTION_READINESS_REVIEW.md), [mcp_proxy_plan.md](mcp_proxy_plan.md), and the 2026-11-03 benchmark runs.

## 0. Summary

| # | Gap | Why it matters | Resolution | Effort |
| --- | --- | --- | --- | --- |
| G1 | Benchmarks are weak (stubs, strawman baseline, 5-case A/B, domain-level accuracy) | The headline claims can't be trusted | Rebuild the benchmark: real tools, stronger baselines, larger N, tool-level accuracy | 1–2 weeks |
| G2 | Speed claims (0.14 ms) are irrelevant to end-to-end results | Misleading emphasis | Reframe the metrics around context cost, accuracy and end-to-end task success | 2 days |
| G3 | Search misses add a failure mode and an extra turn | Could erase the savings | Measure miss rate and recovery cost, then improve retrieval | 1–2 weeks |
| G4 | A process is spawned for every call | Latency and resource cost dominate real workloads | Persistent backend pool with idle reaping, retries and a circuit breaker | 1–2 weeks |
| G5 | Security is thin (trusted manifest, key-name redaction, no rate limits) | Not safe for hostile input | Threat model, rate limits, scopes, stronger redaction, sandboxing | 2–3 weeks |
| G6 | The audit doc overstates readiness | Erodes trust | Evidence-linked status doc, regenerated from tests and benchmarks | 2 days |

Suggested order: **G6 → G1 → G2 → G3 → G4 → G5.** G6 and G2 are cheap and fix credibility first. G1 and G3 produce the evidence that tells you whether G4 and G5 are worth the investment.

---

## G1. Benchmarks are weak

### Problems today
- 993 of 1,000 tools are `internal_stub`, so "1,000-tool scale" only measures search over metadata.
- The baseline dumps all 100 tools into context, which is the worst case and the one everyone already avoids.
- The A/B test has 5 cases, and one 57 s outlier drives the average.
- Accuracy is measured by domain (99.7%), not by choosing the right tool.
- Only one model (`gemma4:12b`, plus `e4b`) is used, and a single run has no variance information.

### Resolution

**1. Build a real tool corpus.**
- Collect real MCP tool definitions from public servers (filesystem, git, fetch, GitHub, Slack, Postgres, and so on). Aim for 300–1,000 distinct tools.
- Keep synthetic tools only as distractors, and mark them clearly as such.
- Record the source and version of every tool in the manifest.
- Make at least 20 tools executable against real or sandboxed backends (for example filesystem, git, SQLite and a mock HTTP server) so end-to-end tasks can complete.

**2. Add stronger baselines.** Compare against these, not just "dump everything":

| Baseline | Description |
| --- | --- |
| B0 | All tool schemas in context (current baseline) |
| B1 | Embedding retrieval (top-k tools injected into context before the model call) |
| B2 | Client-side tool search (the pattern used by hosted tool-search features) |
| B3 | Category menu: model picks a category, then tools |
| P | This proxy (`search_tool` + `execute_tool`) |

**3. Measure the right things.**

| Metric | Definition |
| --- | --- |
| Tool-selection accuracy | Exact tool id chosen, not just domain |
| Parameter validity | Params pass schema validation on first try |
| Task success rate | Task completed correctly, checked by an automatic verifier |
| Turns per task | Model round-trips needed |
| Total tokens per task | Input and output, across all turns |
| End-to-end latency | Wall clock per task |
| Search miss rate | Correct tool not in the returned top-k |

**4. Use enough samples and report variance.**
- At least 200 labelled tasks, spread over easy, ambiguous and multi-step cases.
- At least 3 runs per condition with fixed seeds where the model allows it.
- Report median and p95 latency, not just means. Show confidence intervals for rates.
- Run at least 3 models: one small local, one mid-size local, one hosted frontier model.

**5. Make the runs reproducible.**
- One command runs the full matrix and writes a machine-readable result file under `benches/results/`.
- Commit the corpus, task list and verifier scripts. Do not commit raw traces.
- Pin the model, quantization and server versions in the result metadata.

### Exit criteria
- [ ] Corpus of at least 300 real tools, with at least 20 executable.
- [ ] 5 conditions (B0–B3 plus P) run on at least 200 tasks and 3 models.
- [ ] Results table with CIs for task success, total tokens and latency.
- [ ] One-command reproduction documented in the README.

---

## G2. Reframe the speed claims

### Problem
Search takes 0.14 ms, but LLM calls take 3–15 s and backend calls take 100–300 ms. Leading with search latency invites the objection that it doesn't matter.

### Resolution
1. **Change the headline metrics** in every report to: tokens per task, task success rate, and end-to-end latency. Put search latency in a "system overhead" row with the other overheads.
2. **Show the latency budget** as a breakdown per task: LLM time, search time, validation time, backend startup, backend execution. Use a stacked chart or a table.
3. **Remove or qualify language** like "<1 µs traversal" and "<5 MB RAM" from [mcp_proxy_plan.md](mcp_proxy_plan.md) until a benchmark proves them. The plan already calls them hypotheses. The reports should respect that.
4. **State the actual value proposition** in one paragraph: lower context cost, fewer wrong tool picks on small models, and a policy layer in front of tools.

### Exit criteria
- [ ] Every report leads with tokens, success rate and end-to-end latency.
- [ ] Latency budget breakdown included in the main report.
- [ ] No unproven numeric claims in the plan or README.

---

## G3. Search misses and the extra turn

### Problems today
- Search followed by execute costs at least one extra turn per newly used tool.
- If the model writes a poor query, the right tool never appears, and the task fails or loops.
- The current benchmarks don't measure this cost.

### Resolution

**1. Measure it first.**
- For every task, log: query text, top-k returned, whether the correct tool was in the top-k, and the number of search retries.
- Report miss rate at k = 1, 3, 5, 10, and the extra turns and tokens it cost.
- Break results down by model size. Small models write worse queries.

**2. Improve retrieval, in order of cost:**

| Step | Change |
| --- | --- |
| 1 | Query normalization and synonym/alias expansion (already partly present) |
| 2 | BM25-style scoring over name, summary, tags and parameter names |
| 3 | Better tool descriptions in the manifest (a lint rule: summary at least 8 words, must name the verb and the object) |
| 4 | Optional embedding re-ranking of the top 20 candidates (the plan lists this as optional) |
| 5 | A fallback: when the top score is low, return the top category tree so the model can browse instead of guess |

**3. Reduce the extra turn.**
- Let `search_tool` return the compact schema with the hits (it already does), so the model can call `execute_tool` straight away.
- Add an optional `search_and_execute` hint in docs for models that handle it well. Do not add more tools to the surface without measuring the token cost.
- Cache the last returned tool ids so repeated calls skip search. Document that behaviour for the model in the tool descriptions.

**4. Make failures recoverable.**
- When `execute_tool` gets an unknown id, return an `isError` result with the closest ids (it already returns advice; add suggestions).
- When validation fails, return the failing field and the expected type in model-friendly text.

### Exit criteria
- [ ] Miss rate at k=5 measured per model and reported with CIs.
- [ ] Target: miss rate at k=5 is 5% or lower on the real corpus, or a documented reason it isn't.
- [ ] Average extra turns per task measured and compared against baselines B1–B3.
- [ ] Retrieval changes are accepted only if they improve the miss rate on a held-out query set.

---

## G4. Process-per-call is a real limitation

### Problems today
- Each `execute_tool` call on a stdio backend spawns the child, runs `initialize`, calls the tool, and kills the child.
- That cost (about 90–300 ms for Node) is paid on every call. It would dominate multi-call workloads.
- There is no retry and no circuit breaker.

### Resolution

**1. Persistent backend pool.** Add a `BackendPool` in `mcp-dispatch`:
- One long-lived child per backend (keyed by command + args + env).
- Lazy spawn on first use. Reap after an idle timeout (default 5 min).
- A reader task per child that routes responses to waiting callers by JSON-RPC id. This replaces the current "read lines until id == 2" loop and lets multiple calls share a child.
- Health checks: `ping` before reuse if the child has been idle longer than a threshold.
- Restart on crash with backoff.

**2. Resilience.**
- Per-call timeout (exists) plus cancellation: send `notifications/cancelled` for the request id on timeout.
- Retry only idempotent (`Safe`/`Readonly`) tools, with exponential backoff and jitter. Never auto-retry `StateChanging` or higher.
- Circuit breaker per backend: open after N consecutive failures, half-open after a cool-down. Return an `isError` result that says the backend is temporarily unavailable.

**3. Keep the concurrency cap.** Keep the existing global semaphore, and add a per-backend limit (default 4) so one slow backend can't starve the rest.

**4. Preserve the safety properties already built.**
- Everything must still pass through `check_command_allowed` and the argument checks before a spawn.
- Keep `kill_on_drop(true)` and bounded line reads.
- Add shutdown handling that terminates all pooled children cleanly on exit.

**5. Test it.**
- Integration tests with a mock child: reuse across calls, crash and restart, idle reaping, timeout plus cancellation, breaker open and close.
- A leak test that counts child PIDs before and after a burst of calls.
- Benchmark: per-call latency for the filesystem server with and without the pool.

### Exit criteria
- [ ] Steady-state per-call overhead for a pooled backend is under 20 ms (excluding tool work).
- [ ] No leaked processes after timeouts, crashes and shutdown (tested).
- [ ] Circuit breaker and retry behaviour covered by tests.
- [ ] Benchmark shows the latency improvement versus process-per-call.

---

## G5. Security is thin

### Problems today
- The manifest is fully trusted: whoever edits it chooses which commands run and with which env.
- Redaction is by key name only. Secrets inside string values aren't caught.
- No rate limits or scopes. The shell blocklist is a courtesy, not a boundary.
- Tool output is returned to the model unfiltered apart from truncation and redaction, so prompt injection through tool results is not addressed.

### Resolution

**1. Write the threat model first** (`docs/THREAT_MODEL.md`). At minimum, cover:

| Actor | Capability | Assets at risk |
| --- | --- | --- |
| Malicious or confused model | Chooses tools and params | Files, network, credentials |
| Malicious tool output | Injects instructions into context | Model behaviour, data exfiltration |
| Manifest author | Defines commands and env | Host code execution |
| Local user or other process | Talks to the proxy's stdio or socket | Everything the proxy can reach |
| Compromised backend server | Returns hostile data | Context, other tools |

Declare the trust boundary explicitly. For example: "The manifest and the environment are trusted. Model input and tool output are untrusted."

**2. Harden the manifest path.**
- Require the manifest file to be owned by the running user and not writable by group or others (check mode on Unix). Refuse to start otherwise.
- Add `schema_hash` pinning (the field exists). On load, verify the hash of each tool's schema. Refuse tools whose hash doesn't match a pinned lockfile.
- Support a signed manifest or a checked-in lockfile, so changes are reviewable.

**3. Rate limits and scopes.**
- Token-bucket rate limit per tool and per session (configurable, with safe defaults).
- Scopes: a policy file that maps each client or session to allowed tool ids, categories and max risk level. This extends the existing `allowlist`, `denylist` and `max_risk_level`.
- Human-in-the-loop hook: tools at `StateChanging` or above can require an approval callback before dispatch.

**4. Sandbox the children.** Defence in depth, because allowlisting a binary doesn't limit what it does.
- On Linux, run children under restricted resources: `setrlimit` (CPU, memory, open files), a new process group, a scrubbed environment (pass only declared env vars), and a fixed working directory.
- Optionally support `bwrap`/`firejail` or a container runtime, with read-only mounts and no network by default.
- Document that the sandbox is optional and what it does and doesn't protect.

**5. Improve redaction and output handling.**
- Add value-based detectors for common secret shapes (AWS keys, bearer tokens, private key blocks, `sk-` style keys) over string values, with a unit-tested pattern list.
- Make redaction patterns configurable.
- Wrap tool output in a clearly delimited block marked as untrusted data, and keep instructions out of it. Add a test corpus of known injection strings and verify they stay inside the delimiters.
- Keep the size budget. Add a hard cap on total result size per call and per session.

**6. Audit logging.** Emit a structured log line per execution: timestamp, session, tool id, risk level, policy decision, duration, outcome. Never log params or output at default log levels. Add an opt-in debug mode with redaction applied.

**7. Test and review.**
- Fuzz the JSON-RPC parser and the schema validator (`cargo-fuzz`).
- Property tests: output never exceeds the budget, redaction never leaks seeded secrets.
- Add `cargo audit` and `cargo deny` to CI.
- Get an independent review of the threat model and the policy engine before calling it production ready.

### Exit criteria
- [ ] `THREAT_MODEL.md` written and reviewed.
- [ ] Manifest permission check and schema-hash pinning enforced at startup.
- [ ] Rate limits and per-session scopes in place and tested.
- [ ] Child processes run with resource limits and a scrubbed environment.
- [ ] Value-based redaction and injection-delimiting covered by tests.
- [ ] Fuzzing and `cargo audit` in CI.

---

## G6. The audit doc overstates readiness

### Problem
[PRODUCTION_READINESS_AUDIT.md](reports/PRODUCTION_READINESS_AUDIT.md) marked all 9 items complete while the code still had real gaps (process cleanup, permissive defaults). A status document more optimistic than the code makes every other claim less believable.

### Resolution
1. **Make each status line evidence-linked.** Every checklist row must point to a test name, a benchmark result file or a code location. No evidence, no "complete".
2. **Use three states:** `Verified` (automated test or reproducible benchmark), `Implemented` (code exists, no automated check), `Open`.
3. **Generate what you can.** A small script reads the latest `cargo test` output and benchmark result files and fills in the numbers, so the doc can't drift from reality.
4. **Date it and version it.** Every status doc states the commit it describes. Re-check it on each release.
5. **Reconcile with the readiness review.** Merge the audit into one document, or make the audit link to the review for open items.
6. **Put CI behind it.** The workflow already runs clippy and tests with `--locked`. Add a job that fails when the status doc references a missing test or result file.

### Exit criteria
- [ ] Every "complete" item links to a test or result artifact.
- [ ] Three-state status in use.
- [ ] Doc states the commit it was verified against.
- [ ] CI check for dangling evidence links.

---

## Sequencing and milestones

```mermaid
flowchart LR
    A["Week 1: G6 + G2<br/>credibility fixes"] --> B["Weeks 1-3: G1<br/>real benchmark"]
    B --> C["Weeks 3-5: G3<br/>measure + improve search"]
    C --> D["Weeks 4-6: G4<br/>backend pool"]
    D --> E["Weeks 5-8: G5<br/>security hardening"]
    E --> F["Release gate:<br/>re-review"]
```

| Milestone | Contents | Gate |
| --- | --- | --- |
| M1 | G6, G2 | Docs match evidence; headline metrics reframed |
| M2 | G1 | Reproducible multi-baseline benchmark published |
| M3 | G3 | Miss rate measured; retrieval improved against a held-out set |
| M4 | G4 | Pool shipped; leak and latency tests pass |
| M5 | G5 | Threat model reviewed; hardening and fuzzing in CI |
| Release | Re-run review | Independent review finds no blockers |

## Decision points

- **After M2:** if the proxy does not beat B1 or B2 on task success or total tokens, the pitch should change to the policy and safety layer rather than the context savings.
- **After M3:** if the miss rate stays above target on small models, consider returning a category menu by default instead of free-text search.
- **After M4:** if per-call overhead is still high, consider an in-process backend adapter for common tools.

## Risks

| Risk | Mitigation |
| --- | --- |
| Real-tool corpus is expensive to curate | Start with 100 tools from 5 servers, then grow |
| Hosted-model benchmarks cost money | Cap the matrix, cache prompts, use a smaller sample for hosted models |
| The pool introduces new leak and state bugs | Keep the existing leak tests and add a PID-count test to CI |
| The sandbox is not portable across OSes | Make it optional and document platform support |
| Scope creep | Each gap has exit criteria; do not start the next gap until the previous gate passes |
