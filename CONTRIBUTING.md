# Contributing to `mcp-infundo`

Thank you for your interest in contributing to **`mcp-infundo`**! We welcome bug fixes, security hardening, backend adapters, benchmark corpus expansions, and documentation improvements.

---

## 🧭 Core Engineering Principles

1. **Zero-Trust by Default:** Never weaken a default-deny policy, canonical path check, manifest permission check, bounded reader, or secret redactor for developer convenience. Dev-only conveniences must be gated behind explicit opt-in flags (such as `MCP_DEV_SEED_TOOLS`).
2. **Evidence-Linked Claims:** Every security guarantee or performance claim in [`docs/reports/PRODUCTION_READINESS_AUDIT.md`](docs/reports/PRODUCTION_READINESS_AUDIT.md) is verified in CI by [`tools/verify_audit_evidence.py`](tools/verify_audit_evidence.py). If you add or rename a security test or audit item, run the verifier before opening a PR.
3. **Honest Benchmarking:** Never introduce answer-key fallbacks, asymmetric scoring rules, or cherry-picked baselines into [`benchmarks/suite_skeptical_gaps.py`](benchmarks/suite_skeptical_gaps.py). Report confidence intervals and paired significance tests using [`tools/analyze_benchmark.py`](tools/analyze_benchmark.py).

---

## 🛠️ Development Environment Setup

### Prerequisites
- **Rust:** Stable toolchain (`1.80+`, 2021 edition) via [`rustup`](https://rustup.rs/)
- **Python:** `3.10+` (for verification scripts and evaluation harnesses)
- **Node.js (optional):** `v18+` with `@modelcontextprotocol/server-filesystem` installed globally if running the real `stdio` micro-benchmarks in `suite_skeptical_gaps.py`
- **Ollama (optional):** Required only when running end-to-end LLM evaluations (`gemma4:e4b`, `gemma4:12b`)

### Build & Run Tests

```bash
# 1. Build the entire workspace
cargo build --workspace

# 2. Run all unit, policy, and stdio integration tests (49 tests)
cargo test --workspace --locked

# 3. Check formatting and strict Clippy lints
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings

# 4. Run the audit evidence verifier and the 350-line file limit
python3 tools/verify_audit_evidence.py
python3 tools/check_file_length.py
```

---

## 📂 Workspace Structure

| Crate / Directory | Purpose | Where to Add Tests |
| :--- | :--- | :--- |
| [`crates/mcp-core`](crates/mcp-core) | Domain models, JSON-RPC wire types, bounded I/O (`io.rs`) | Inline `#[cfg(test)]` in [`crates/mcp-core/src/config.rs`](crates/mcp-core/src/config.rs); bounded-reader tests in [`crates/mcp-dispatch/src/stdio_child_test.rs`](crates/mcp-dispatch/src/stdio_child_test.rs) |
| [`crates/mcp-registry`](crates/mcp-registry) | Category arena tree, BM25 + synonym index, schema pruning, manifest loader | [`crates/mcp-registry/src/index_test.rs`](crates/mcp-registry/src/index_test.rs) |
| [`crates/mcp-policy`](crates/mcp-policy) | Command allowlist, risk levels, rate limiter, JSON Schema validation, secret redaction | [`crates/mcp-policy/src/policy_test.rs`](crates/mcp-policy/src/policy_test.rs) |
| [`crates/mcp-dispatch`](crates/mcp-dispatch) | Dispatcher, semaphore, circuit breaker, `StdioChildAdapter` process pool | [`stdio_child_test.rs`](crates/mcp-dispatch/src/stdio_child_test.rs), [`stdio_probe_test.rs`](crates/mcp-dispatch/src/stdio_probe_test.rs) |
| [`crates/mcp-server`](crates/mcp-server) | Concurrent `stdio` transport and MCP `search_tool` / `execute_tool` handler | [`handler_test.rs`](crates/mcp-server/src/handler_test.rs); end-to-end in [`crates/mcp-server/tests/`](crates/mcp-server/tests) |
| [`benchmarks/`](benchmarks) & [`tools/`](tools) | Multi-baseline evaluation harness, statistical analysis, and CI audit verifier | Run `python3 tools/verify_audit_evidence.py` |

---

## ✅ Pull Request Checklist

Before submitting a Pull Request, please ensure:

- [ ] `cargo fmt --all -- --check` passes with no diffs.
- [ ] `cargo clippy --workspace --all-targets --locked -- -D warnings` passes with **zero** warnings.
- [ ] `cargo test --workspace --locked` passes all unit and integration tests.
- [ ] `python3 tools/verify_audit_evidence.py` exits `0`.
- [ ] New security controls or bug fixes include a regression test in the appropriate `*_test.rs` module.
- [ ] [`CHANGELOG.md`](CHANGELOG.md) is updated under the `[Unreleased]` section for user-facing or security-relevant changes.

---

## 📜 License

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this repository by you shall be licensed under the **[Apache License, Version 2.0](LICENSE)**, without any additional terms or conditions.
