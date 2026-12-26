<div align="center">

<img src="docs/assets/mcp-infundo-logo.svg" alt="mcp-infundo logo" width="96" height="96" />

# ⚡ `mcp-infundo`

**Funnel 1,000+ Model Context Protocol (MCP) tools into 2 meta-tools (`~106 tokens`), cut per-task tokens by ~77–81%, and enforce zero-trust policy in front of your MCP servers.**  
*A high-performance, zero-trust Rust gateway with in-memory BM25 retrieval, persistent child process pooling, and fail-closed security policy enforcement.*

[![CI](https://github.com/hawfinchtechnologies/mcp-infundo/actions/workflows/ci.yml/badge.svg)](https://github.com/hawfinchtechnologies/mcp-infundo/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/hawfinchtechnologies/mcp-infundo?logo=github)](https://github.com/hawfinchtechnologies/mcp-infundo/releases/latest)
[![Listed on mcpservers.org](https://mcpservers.org/badge.svg)](https://mcpservers.org/servers/hawfinchtechnologies/mcp-infundo)
[![Rust 2021](https://img.shields.io/badge/rust-2021_edition-orange.svg?logo=rust)](Cargo.toml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![MCP 2024-11-05](https://img.shields.io/badge/MCP-2024--11--05-blue.svg)](crates/mcp-server/src/handler.rs)
[![Tests](https://img.shields.io/badge/tests-54_passing-brightgreen.svg)](crates/mcp-server/tests/discovery_test.rs)
[![Search p50](https://img.shields.io/badge/BM25_search_p50-0.36ms-success.svg)](docs/reports/BENCHMARK_REPORT.md)
[![Warm Dispatch p50](https://img.shields.io/badge/pooled_stdio_p50-0.28ms_(224x)-blueviolet.svg)](docs/reports/BENCHMARK_REPORT.md)

<br />

<img src="docs/assets/mcp-infundo-banner.svg" alt="mcp-infundo Architecture & Performance Banner" width="100%" />

<br />

[**Why `mcp-infundo`?**](#-why-mcp-infundo) •
[**Architecture**](#️-architecture) •
[**Benchmarks**](#-benchmarks--empirical-evaluation) •
[**Security Model**](#️-zero-trust-security-layer) •
[**Quickstart**](#-quickstart) •
[**Docs**](#-documentation-map) •
[**Contributing & License**](#-contributing-security--license)

</div>

---

## 🎬 Live Demo

<div align="center">
  <img src="docs/assets/mcp-infundo-demo.gif" alt="mcp-infundo live terminal demo: tools/list (0.08 ms), BM25 search_tool (0.35 ms), fail-closed risk gate, and warm pooled execute_tool (0.18 ms) with secret redaction" width="100%" />
</div>

*Captured live against `mcp-infundo` v0.1.19 and the 1,000-tool manifest (`benches/data/1000_tools_manifest.json`).*

---

## 🔥 Why `mcp-infundo`?

Connecting an LLM agent to dozens of MCP servers breaks down in production for three reasons:
1. **Prompt Token Explosion:** Dumping 100 tool schemas into an LLM prompt costs **~15,005 tokens** (`~162,681 tokens` at 1,000 tools) before the user even says *"hello"*.
2. **Small-Model Attention Collapse:** Local and edge models (`4B–12B` parameters) suffer severe accuracy degradation and 17s–45s prefill latency when forced to scan hundreds of near-duplicate JSON schemas.
3. **Unchecked Execution & Process Storms:** Naive MCP routers cold-spawn child processes on every call (`~79 ms` overhead), trust unvalidated LLM arguments, leak API keys in tool outputs, and lack circuit breakers or rate limits.

**`mcp-infundo`** sits between your MCP client (Claude Desktop, Cursor, custom agents) and your child MCP servers. Regardless of whether you register **10 or 10,000 tools** behind it, the LLM only ever sees **two meta-tools**:

| Meta-Tool | Footprint | Responsibility |
| :--- | :---: | :--- |
| **`search_tool`** | `~53 tokens` | Searches the in-memory arena graph + BM25 inverted index (`0.36 ms` p50) with field weighting and synonym expansion, returning pruned, compact JSON schemas for the top-$k$ matches. |
| **`execute_tool`** | `~53 tokens` | Validates parameters against the pinned JSON Schema, enforces canonical command allowlists and token-bucket rate limits, dispatches to a warm pooled child worker (`0.28 ms` p50), and redacts secrets before returning bounded output. |

---

## 📊 At a Glance: Verified Numbers

| Metric | Standard MCP Dump (`B0`) | **`mcp-infundo` (`P`)** | Result |
| :--- | :---: | :---: | :---: |
| **Upfront `tools/list` Context (100 tools)** | `15,005 tokens` | **`106 tokens`** | **99.3% reduction** |
| **Upfront `tools/list` Context (1,000 tools)** | `162,681 tokens` | **`106 tokens`** | **99.9% reduction** |
| **Tokens per Task (median, 5 models)** | `5,551–5,908` | **`1,047–1,327`** | **77–81% fewer** (consistent on every model) |
| **Capability Accuracy vs. `B0`** | model-dependent | model-dependent | **Significantly better on 3 of 5 models** (+23 pts), no significant difference on the 2 strongest |
| **Backend `stdio` Dispatch Latency (p50)** | `79.26 ms` (cold spawn) | **`0.275 ms`** (warm pool) | **224× faster** |

> [!IMPORTANT]
> **What the evidence supports (and what it does not).** Across five models (`gemma4:e4b`, `gemma4:12b`, `gemma-4-26b-a4b`, `gpt-4.1-mini`, `qwen3.5-9b`), `mcp-infundo` reliably **cuts prompt tokens by ~77–81%** and **significantly improves accuracy over a full-schema dump on the weaker models** (`p ≤ 0.008` on three of them). On the strongest models (`gpt-4.1-mini`, `qwen3.5-9b`) a full dump already works, so accuracy is statistically unchanged and the benefit is cost and tail latency. It does **not** consistently beat simple client-side retrieval (`B2`) on accuracy: it is significantly *better* on `gemma4:e4b` (`p < 0.0001`), significantly *worse* on `gemma-4-26b-a4b` (`p = 0.022`), and tied elsewhere. The case for `mcp-infundo` is **token/cost reduction plus a server-side security, validation and process-pooling gateway that works with any MCP client** — not guaranteed higher accuracy than other retrieval schemes.

> [!NOTE]
> **Where does the speedup come from?** End-to-end task latency is dominated by LLM inference (seconds); the proxy's BM25 search (`0.36 ms` p50) and policy + warm backend execution (`1.2–3.0 ms`) are about `0.03%` of turn time. Any speedup on self-hosted models comes from shrinking the prefill context by ~78%. See the [full multi-baseline report](docs/reports/BENCHMARK_REPORT.md) for the `B1` (pre-retrieved), `B2` (client-search) and `B3` (category-menu) baselines.

---

## 🏗️ Architecture

<div align="center">
  <img src="docs/assets/mcp-infundo-architecture.svg" alt="mcp-infundo Zero-Trust Gateway Architecture" width="100%" />
</div>

### How a 2-Turn Tool Call Flows

#### Step 1 — `tools/list`: Constant `~106 Token` Surface
Instead of dumping 1,000 tool schemas (`162,681 tokens`) into the prompt, the proxy exposes only `search_tool` and `execute_tool`:

```json
{
  "tools": [
    {
      "name": "search_tool",
      "description": "Search the tool registry by keyword/category and return compact schemas.",
      "inputSchema": {
        "type": "object",
        "properties": {
          "query": { "type": "string" },
          "category": { "type": "string" },
          "limit": { "type": "integer", "default": 5 }
        },
        "required": ["query"]
      }
    },
    {
      "name": "execute_tool",
      "description": "Validate parameters against schema & policy, then execute a registered tool.",
      "inputSchema": {
        "type": "object",
        "properties": {
          "tool_id": { "type": "string" },
          "params": { "type": "object" }
        },
        "required": ["tool_id"]
      }
    }
  ]
}
```

#### Step 2 — Turn 1 (`search_tool`): Sub-Millisecond BM25 + Synonym Retrieval
The model writes a short search query; the proxy searches 1,000+ tools in **`0.36 ms` p50** and returns pruned, compact schemas:

```json
// Request:
{ "name": "search_tool", "arguments": { "query": "filesystem read file", "limit": 5 } }

// Response (~0.36 ms):
{
  "matches": [
    {
      "id": "read_file",
      "name": "read_file",
      "summary": "Read the complete contents of a file from the file system.",
      "category_path": ["filesystem", "read"],
      "risk_level": "readonly",
      "compact_schema": {
        "type": "object",
        "properties": { "path": { "type": "string" } },
        "required": ["path"]
      }
    }
  ]
}
```

#### Step 3 — Turn 2 (`execute_tool`): Policy Check, Warm Pooled Dispatch & Redaction
The proxy verifies the canonical binary allowlist, risk level, token-bucket rate limit, and full JSON Schema, dispatches to a warm pooled child worker in **`0.28 ms` p50**, scrubs secrets, and wraps the output in prompt-injection delimiters:

```json
// Request:
{
  "name": "execute_tool",
  "arguments": { "tool_id": "read_file", "params": { "path": "/workspace/config.json" } }
}

// Response (~0.28 ms dispatch):
{
  "content": [
    {
      "type": "text",
      "text": "<untrusted_tool_output>\n{\"status\":\"ok\",\"data\":{\"api_key\":\"[REDACTED]\",\"port\":8080}}\n</untrusted_tool_output>"
    }
  ]
}
```

---

## 📈 Benchmarks & Empirical Evaluation

<p align="center">
  <img src="docs/assets/mcp-infundo-benchmarks.svg" alt="mcp-infundo Empirical Benchmark Suite — Capability Accuracy, Token & Latency Compression, BM25 Recall@k, and Warm Process Pool" width="100%" />
</p>

We evaluated `mcp-infundo` across **five architecture baselines (`B0–B3 + P`)** on **five models**: two local models via Ollama (`gemma4:e4b`, $N=102$; `gemma4:12b`, $N=52$) and three hosted models via OpenRouter (`openai/gpt-4.1-mini`, $N=52$; `google/gemma-4-26b-a4b-it`, $N=102$; `qwen/qwen3.5-9b`, $N=102$), all at `temperature=0.0`, `seed=42`, thinking disabled. In both two-turn retrieval baselines (`B2` and `P`), **the model writes its own search query** on Turn 1 with zero fallback to the answer key.

### Cross-Model Summary (capability accuracy, paired two-sided exact McNemar tests)

| Model | $N$ | `B0` dump | `B2` client search | **`P` mcp-infundo** | `P` vs `B0` | `P` vs `B2` | Tokens/task `B0` → `P` |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `gemma4:e4b` | 102 | 65.7% | 58.8% | **89.2%** | **+23.5 pts, `p=0.0002`** | **`P` better, `p<0.0001`** | 5,908 → 1,309 (−78%) |
| `gemma4:12b` | 52 | 71.2% | 98.1% | **94.2%** | **+23.0 pts, `p=0.008`** | no sig. diff (`p=0.63`) | 5,879 → 1,318 (−78%) |
| `gemma-4-26b-a4b` | 102 | 64.7%\* | 97.1% | **88.2%** | **+23.5 pts, `p<0.0001`** | **`B2` better, `p=0.022`** | 5,893 → 1,327 (−77%) |
| `gpt-4.1-mini` | 52 | 84.6% | 94.2% | **92.3%** | +7.7 pts, `p=0.39` (n.s.) | no sig. diff (`p=1.0`) | 5,551 → 1,047 (−81%) |
| `qwen3.5-9b` | 102 | 99.0% | 97.1% | **98.0%** | −1.0 pt, `p=1.0` (n.s.) | no sig. diff (`p=1.0`) | 5,572 → 1,257 (−77%) |

\* `B0` returned **21/102 empty replies** on `gemma-4-26b-a4b` (likely thinking-mode output exhausting the 160-token budget on the long prompt), which are scored as failures and inflate the gap; counting only non-empty replies `B0` is at most `81.5%`. `B0` also had 7/102 (`e4b`) and 12/52 (`12b`) empty replies.

### 1. Multi-Baseline End-to-End Comparison (`gemma4:e4b`, $N=102$)

| Cond. | Architecture Baseline | Calls / Task | Tokens / Task (Mean / p50) | Latency ms (Mean / p50) | Capability Acc. `[95% CI]` | Exact ID Acc. `[95% CI]` |
| :--- | :--- | :---: | :---: | :---: | :---: | :---: |
| **`B0`** | **100-Tool Full Schema Dump** (target + sibling variants) | 1.00 | 5,923 / 5,908 | 17,568 / 17,306 | `65.7%` `[56, 74]` | `20.6%` `[14, 29]` |
| **`B1`** | **Pre-Retrieved Top-5** (1-turn client-side BM25 injection) | 1.00 | 1,141 / 1,130 | 4,988 / 4,915 | `81.4%` `[73, 88]` | `34.3%` `[26, 44]` |
| **`B2`** | **Client-Side Search** (2-turn, model query, raw schemas) | 2.00 | 1,151 / 1,128 | 4,618 / 4,368 | `58.8%` `[49, 68]` | `24.5%` `[17, 34]` |
| **`B3`** | **Category Menu** (2-turn hierarchical browse) | 2.00 | 3,048 / 3,084 | 9,934 / 9,663 | `97.1%` `[92, 99]` | `41.2%` `[32, 51]` |
| **`P`** | **⚡ `mcp-infundo`** (2-turn, model query, compact schemas + policy + pool) | **1.99** | **1,306 / 1,309** | **5,557 / 5,555** | **`89.2%` `[82, 94]`** | **`37.3%` `[28, 47]`** |

### 2. Multi-Baseline End-to-End Comparison (`gemma4:12b`, $N=52$)

| Cond. | Architecture Baseline | Calls / Task | Tokens / Task (Mean / p50) | Latency ms (Mean / p50) | Capability Acc. `[95% CI]` | Exact ID Acc. `[95% CI]` |
| :--- | :--- | :---: | :---: | :---: | :---: | :---: |
| **`B0`** | **100-Tool Full Schema Dump** (target + sibling variants) | 1.00 | 5,904 / 5,879 | 45,461 / 44,527 | `71.2%` `[58, 82]` | `25.0%` `[15, 38]` |
| **`B1`** | **Pre-Retrieved Top-5** (1-turn client-side BM25 injection) | 1.00 | 1,101 / 1,084 | 9,894 / 10,142 | `90.4%` `[79, 96]` | `44.2%` `[32, 58]` |
| **`B2`** | **Client-Side Search** (2-turn, model query, raw schemas) | 2.00 | 1,175 / 1,142 | 10,307 / 9,756 | `98.1%` `[90, 100]` | `51.9%` `[39, 65]` |
| **`B3`** | **Category Menu** (2-turn hierarchical browse) | 2.00 | 3,024 / 2,990 | 24,206 / 23,967 | `94.2%` `[84, 98]` | `38.5%` `[26, 52]` |
| **`P`** | **⚡ `mcp-infundo`** (2-turn, model query, compact schemas + policy + pool) | **2.00** | **1,336 / 1,318** | **11,884 / 11,752** | **`94.2%` `[84, 98]`** | **`50.0%` `[37, 63]`** |

### 3. Multi-Baseline End-to-End Comparison (`openai/gpt-4.1-mini`, $N=52$ via OpenRouter)

| Cond. | Architecture Baseline | Calls / Task | Tokens / Task (Mean / p50) | Latency ms (Mean / p50 / p95) | Capability Acc. `[95% CI]` | Exact ID Acc. `[95% CI]` |
| :--- | :--- | :---: | :---: | :---: | :---: | :---: |
| **`B0`** | **100-Tool Full Schema Dump** (target + sibling variants) | 1.00 | 5,565 / 5,551 | 5,412 / 4,304 / **16,011** | `84.6%` `[72, 92]` | `36.5%` `[25, 50]` |
| **`B1`** | **Pre-Retrieved Top-5** (1-turn client-side BM25 injection) | 1.00 | 875 / 845 | 2,765 / 2,273 / 3,434 | `92.3%` `[82, 97]` | `38.5%` `[26, 52]` |
| **`B2`** | **Client-Side Search** (2-turn, model query, raw schemas) | 2.00 | 1,039 / 1,025 | 4,328 / 4,022 / 7,241 | `94.2%` `[84, 98]` | `44.2%` `[32, 58]` |
| **`B3`** | **Category Menu** (2-turn hierarchical browse) | 2.00 | 2,694 / 2,714 | 4,606 / 4,385 / 6,149 | `98.1%` `[90, 100]` | `38.5%` `[26, 52]` |
| **`P`** | **⚡ `mcp-infundo`** (2-turn, model query, compact schemas + policy + pool) | **2.00** | **1,056 / 1,047** | **4,358 / 4,108 / 5,954** | **`92.3%` `[82, 97]`** | **`42.3%` `[30, 56]`** |

### 4. Multi-Baseline End-to-End Comparison (`google/gemma-4-26b-a4b-it`, $N=102$ via OpenRouter)

| Cond. | Architecture Baseline | Calls / Task | Tokens / Task (p50) | Latency ms (p50 / p95) | Capability Acc. `[95% CI]` | Exact ID Acc. |
| :--- | :--- | :---: | :---: | :---: | :---: | :---: |
| **`B0`** | **100-Tool Full Schema Dump** | 1.00 | 5,893 | 2,634 / 3,671 | `64.7%` `[55, 73]` | `21.6%` |
| **`B1`** | **Pre-Retrieved Top-5** | 1.00 | 1,150 | 1,675 / 2,561 | `69.6%` `[60, 78]` | `29.4%` |
| **`B2`** | **Client-Side Search** | 2.00 | 1,147 | 2,567 / 4,193 | `97.1%` `[92, 99]` | `41.2%` |
| **`B3`** | **Category Menu** | 2.00 | 3,122 | 3,261 / 4,783 | `82.4%` `[74, 89]` | `32.4%` |
| **`P`** | **⚡ `mcp-infundo`** | **2.00** | **1,327** | **2,719 / 3,965** | **`88.2%` `[81, 93]`** | **`41.2%`** |

`P` vs `B0`: 29 vs 5 discordant tasks (`p < 0.0001`); vs `B1`: 25 vs 6 (`p = 0.0009`); vs `B3`: 15 vs 9 (`p = 0.31`); vs `B2`: 2 vs 11 (`p = 0.022`, `B2` better). `P`'s own search put the target in the top 5 on 93/102 tasks vs 101/102 for `B2`.

### 5. Multi-Baseline End-to-End Comparison (`qwen/qwen3.5-9b`, $N=102$ via OpenRouter)

| Cond. | Architecture Baseline | Calls / Task | Tokens / Task (p50) | Latency ms (p50 / p95) | Capability Acc. `[95% CI]` | Exact ID Acc. |
| :--- | :--- | :---: | :---: | :---: | :---: | :---: |
| **`B0`** | **100-Tool Full Schema Dump** | 1.00 | 5,572 | 2,717 / 3,634 | `99.0%` `[95, 100]` | `34.3%` |
| **`B1`** | **Pre-Retrieved Top-5** | 1.00 | 1,047 | 1,345 / 2,248 | `100%` `[96, 100]` | `36.3%` |
| **`B2`** | **Client-Side Search** | 2.00 | 1,055 | 2,553 / 3,481 | `97.1%` `[92, 99]` | `42.2%` |
| **`B3`** | **Category Menu** | 2.00 | 2,741 | 3,002 / 5,174 | `95.1%` `[89, 98]` | `40.2%` |
| **`P`** | **⚡ `mcp-infundo`** | **2.00** | **1,257** | **2,494 / 3,507** | **`98.0%` `[93, 99.5]`** | **`42.2%`** |

Every condition is at the accuracy ceiling on this model; no paired difference against `P` is significant (`p ≥ 0.375`). The only clear effect is the ~77% token reduction.

### 6. Retrieval Recall & Persistent Worker Pool Micro-Benchmarks

| Subsystem | Benchmark Target | Mean | Median (p50) | p95 | Key Takeaway |
| :--- | :--- | :---: | :---: | :---: | :--- |
| **In-Memory Search (`mcp-registry`)** | 200 queries over 1,000 tools (BM25 + synonyms) | `0.652 ms` | **`0.361 ms`** | `1.405 ms` | **99.0% Recall@5** (`1.0%` miss rate); **100% Recall@10** |
| **Cold Child Spawn** | Node.js `@modelcontextprotocol/server-filesystem` | `79.26 ms` | `79.26 ms` | `79.26 ms` | Spawning + MCP `initialize` handshake per call |
| **Warm Process Pool (`mcp-dispatch`)** | `StdioChildAdapter` persistent worker ($N=20$) | `0.350 ms` | **`0.275 ms`** | **`0.923 ms`** | **224.3× speedup**, zero zombie/orphan processes |

> [!IMPORTANT]
> **Honest Interpretation of the Results:**
> - **Token and cost reduction is the robust result.** Median tokens per task fall by `77–81%` on all five models, and cut `gpt-4.1-mini` API cost by `81%` and its `p95` latency by `2.7×` (`16.01 s` → `5.95 s`).
> - **Accuracy vs. a full dump depends on the model.** `P` is significantly better than `B0` on the three weaker/medium models (`p ≤ 0.008`). On `gpt-4.1-mini` (`p = 0.39`) and `qwen3.5-9b` (`p = 1.0`), which handle 100 schemas well, there is no significant difference. Part of the `B0` deficit on some models is empty replies (see footnote above), not wrong answers.
> - **`P` is not a retrieval-accuracy win over simple client-side search.** `B2` is significantly better on `gemma-4-26b-a4b` (`p = 0.022`), `P` is significantly better on `gemma4:e4b` (`p < 0.0001`), and the rest are ties. On `gemma-4-26b-a4b`, `P`'s search missed the target in the top 5 on 9 tasks where `B2` missed 1 — a known area to investigate. `P` vs. the category menu (`B3`) is a statistical tie on every model tested, at ~2.4× fewer tokens.
> - **Choose `mcp-infundo` for the gateway, not for accuracy alone:** token/cost reduction, server-side schema validation, risk gating, rate limiting, secret redaction and a warm process pool that works with any MCP client without modifying it.
> - **Caveats:** the corpus is synthetic with near-duplicate tool variants; exact-tool-ID accuracy is only `21–52%` for every condition; the `gemma4:12b` and `gpt-4.1-mini` runs have only $N=52$ (wide confidence intervals). Full methodology is in [`docs/reports/BENCHMARK_REPORT.md`](docs/reports/BENCHMARK_REPORT.md).

---

## 🛡️ Zero-Trust Security Layer

Every `execute_tool` call passes through a **fail-closed security pipeline** before touching a child process, and every tool response is sanitized before returning to the LLM:

| Protection Layer | Implementation | Threat Mitigated |
| :--- | :--- | :--- |
| **Canonical Binary Allowlist** | [`PolicyEngine`](crates/mcp-policy/src/engine.rs) resolves `MCP_ALLOWED_COMMANDS` via `std::fs::canonicalize`. Denies all commands by default; permanently blocks shells/wrappers (`sh`, `bash`, `zsh`, `env`, `sudo`, `nohup`) and inline-code flags (`-c`, `-e`, `--eval`). | Arbitrary host command execution & path spoofing |
| **Manifest Integrity & Hash Pinning** | [`loader.rs`](crates/mcp-registry/src/loader.rs) refuses group/world-writable manifests (`mode & 0o022 != 0`) on Unix. [`Registry::register`](crates/mcp-registry/src/registry.rs) verifies pinned SHA-256 `schema_hash` digests. | Manifest tampering & silent tool schema rug-pulls |
| **Least-Privilege Risk Gate** | Tools declare `safe`, `readonly`, `state_changing`, `destructive`, or `critical`. Defaults to `readonly` unless raised via `MCP_MAX_RISK_LEVEL`. | Unauthorized destructive or state-mutating calls |
| **JSON Schema Validation** | [`validate_params`](crates/mcp-policy/src/validator.rs) validates tool arguments against the full JSON Schema before dispatch and returns actionable error hints on mismatch. | Malformed or hallucinated tool arguments |
| **Per-Tool Rate Limiting & Concurrency** | [`RateLimiter`](crates/mcp-policy/src/rate_limit.rs) enforces a token bucket per tool (`MCP_RATE_LIMIT_PER_MIN`), backed by a global semaphore (`MCP_MAX_CONCURRENCY`) and per-backend [`CircuitBreaker`](crates/mcp-dispatch/src/breaker.rs). | Runaway agent loops & backend DoS |
| **Scrubbed Process Isolation** | [`StdioChildAdapter`](crates/mcp-dispatch/src/stdio_child.rs) spawns children with `env_clear()` (passing only safe system vars + declared manifest `env`), `process_group(0)`, `kill_on_drop(true)`, and a 16 MB line cap ([`read_bounded_line`](crates/mcp-core/src/io.rs)). | Host credential leakage, pipe deadlocks, & OOM frames |
| **Recursive Secret Redaction & Injection Guard** | [`redact_secrets`](crates/mcp-policy/src/redact.rs) scrubs sensitive keys and token patterns (`sk-`, `ghp_`, `AKIA`, `Bearer`, PEM blocks). [`wrap_untrusted_output`](crates/mcp-policy/src/redact.rs) neutralizes closing tags and wraps output in `<untrusted_tool_output>`. | Credential exfiltration & indirect prompt injection |

See [`docs/THREAT_MODEL.md`](docs/THREAT_MODEL.md) and [`docs/reports/PRODUCTION_READINESS_AUDIT.md`](docs/reports/PRODUCTION_READINESS_AUDIT.md) for the complete security ledger.

---

## 🚀 Quickstart

### 1. Install

**Option A — download a prebuilt binary** from the [latest release](https://github.com/hawfinchtechnologies/mcp-infundo/releases/latest) (Linux x86_64/aarch64, macOS arm64/x86_64, Windows x86_64):

```bash
tar -xzf mcp-infundo-linux-x86_64.tar.gz && chmod +x mcp-infundo
```

**Option B — build from source** (Rust stable):

```bash
git clone https://github.com/hawfinchtechnologies/mcp-infundo.git
cd mcp-infundo
cargo build --release
```

The compiled binary is placed at `./target/release/mcp-infundo`.

> [!TIP]
> The proxy refuses manifests and configs that are group- or world-writable. If you see "Insecure manifest permissions", run `chmod 644 <manifest>.json`.

### 2. Run Locally with the Sample Manifest

```bash
# Sets MCP_MANIFEST_PATH and canonical MCP_ALLOWED_COMMANDS for local testing
source tools/bench_env.sh
./target/release/mcp-infundo
```

### 3. Connect to Claude Desktop, Cursor, or Any MCP Client

Add `mcp-infundo` to your `claude_desktop_config.json` (or `.cursor/mcp.json`):

```json
{
  "mcpServers": {
    "mcp-infundo": {
      "command": "/absolute/path/to/mcp-infundo/target/release/mcp-infundo",
      "env": {
        "MCP_MANIFEST_PATH": "/absolute/path/to/mcp-infundo/benches/data/1000_tools_manifest.json",
        "MCP_ALLOWED_COMMANDS": "/usr/bin/node,/usr/local/bin/npx",
        "MCP_MAX_RISK_LEVEL": "readonly",
        "MCP_MAX_CONCURRENCY": "8",
        "MCP_RATE_LIMIT_PER_MIN": "600"
      }
    }
  }
}
```

### 4. Configuration Reference

| Environment Variable | Default | Description |
| :--- | :--- | :--- |
| `MCP_CONFIG_PATH` | *Unset* | Path to Claude Desktop (`mcpServers`) or native Funnel child server configuration file (`0644`/`0600` on Unix). Makes `MCP_MANIFEST_PATH` optional. |
| `MCP_MANIFEST_PATH` | *Required if no config* | Path to the JSON tool manifest (must be mode `0644` or `0600` on Unix; startup fails closed if missing or group/world-writable). |
| `MCP_ALLOWED_COMMANDS` | *None (Deny All)* | Comma-separated list of executables that `stdio` child backends are permitted to run. Resolved via `canonicalize()` at startup. |
| `MCP_MAX_RISK_LEVEL` | `readonly` | Maximum allowed tool risk tier: `safe`, `readonly`, `state_changing`, `destructive`, or `critical`. Set to `state_changing` to execute discovered tools. |
| `MCP_PROBE_TIMEOUT_MS` | `10000` | Per-server handshake and `tools/list` probe timeout in milliseconds. |
| `MCP_STARTUP_DISCOVERY_MS` | `15000` | Startup discovery deadline in milliseconds. Probing continues in background if stragglers exceed deadline. |
| `MCP_EXPOSE_REFRESH_TOOL` | *Unset (0)* | When set to `1`, exposes the `refresh_tools` meta-tool (adds a 3rd tool to `tools/list`). Default is 0 (exactly 2 meta-tools). |
| `MCP_ACCEPT_SCHEMA_CHANGES` | *Unset (0)* | When set to `1`, auto-accepts changed child tool schemas on refresh instead of quarantining previous definitions. |
| `MCP_MAX_CONCURRENCY` | `8` | Maximum concurrent backend executions across the dispatcher semaphore. |
| `MCP_MAX_OUTPUT_BYTES` | `4096` | Default maximum response size in bytes before truncation (invalid or `0` falls back to `4096`). Can also be overridden per tool via `max_output_bytes` in manifests or `default_max_output_bytes` / `max_output_bytes_overrides` in server config. |
| `MCP_RATE_LIMIT_PER_MIN` | `600` | Per-tool token-bucket rate limit (requests per minute). |
| `MCP_REQUIRE_SCHEMA_HASH` | *Unset* | When set to `1` or `true`, refuses to register any manifest tool that lacks a pinned SHA-256 `schema_hash`. |
| `MCP_DEV_SEED_TOOLS` | *Unset* | Development only: allows fallback to `benches/data` or built-in stub tools when neither manifest nor config is set. |

### 5. Dynamic Child Server Discovery

`mcp-infundo` can dynamically ingest tools directly from downstream child MCP servers configured in standard Claude Desktop format (`{"mcpServers": { ... }}`) or native Funnel format:

```json
{
  "mcpServers": {
    "sqlite": {
      "command": "uvx",
      "args": ["mcp-server-sqlite", "--db-path", "/workspace/app.db"],
      "default_risk_level": "readonly",
      "trust_annotations": true
    },
    "filesystem": {
      "command": "npx",
      "args": ["-y", "@modelcontextprotocol/server-filesystem", "/workspace/allowed"],
      "risk_overrides": {
        "read_file": "readonly",
        "write_file": "state_changing"
      },
      "max_output_bytes_overrides": {
        "read_file": 32768
      }
    }
  }
}
```

- **Protocol Handshake:** Automatically executes `initialize` -> `notifications/initialized` -> `tools/list` (with `nextCursor` pagination support up to 10 pages).
- **Warm Pool Reuse:** Workers spawned during probing remain warm in the persistent process pool, eliminating cold-spawn latency when tools are executed.
- **Fail-Closed Zero Trust:** Discovered tools default to `StateChanging` risk tier unless overridden by operator configuration or `trust_annotations: true`. Shells and inline code flags remain blocked.
- **Off-Lock Atomic Swaps:** Registries and BM25 indices are constructed in memory off-lock; swapping occurs under a sub-microsecond write lock, preserving `p50 <= 0.5 ms` search latency.
- **Schema Quarantine:** Tool schema mutations during refresh are quarantined by default (preserving the old tool schema) unless opted in via `MCP_ACCEPT_SCHEMA_CHANGES=1`.
- **Reload Triggers:** Dynamic updates trigger automatically via config file modification time polling (2s debounced) or Unix `SIGHUP` signals, without requiring an in-prompt meta-tool.

---

## 🧩 Workspace Architecture

`mcp-infundo` is structured as a modular 5-crate Rust workspace with zero cyclic dependencies:

| Crate | Path | Responsibility |
| :--- | :--- | :--- |
| **`mcp-core`** | [`crates/mcp-core`](crates/mcp-core) | Core domain models (`ToolNode`, `BackendConfig`, `RiskLevel`), MCP JSON-RPC protocol types, error taxonomy, and the 16 MB bounded stream reader (`read_bounded_line`). |
| **`mcp-registry`** | [`crates/mcp-registry`](crates/mcp-registry) | Arena-allocated category tree, BM25 inverted index with query normalization & synonym expansion, compact schema pruner, SHA-256 schema hash verifier, and manifest loader. |
| **`mcp-policy`** | [`crates/mcp-policy`](crates/mcp-policy) | Fail-closed policy engine, canonical binary allowlist, JSON Schema validator, per-tool token-bucket rate limiter, 4 KB response budget truncator, and recursive secret redactor. |
| **`mcp-dispatch`** | [`crates/mcp-dispatch`](crates/mcp-dispatch) | Dispatcher with global concurrency semaphore, idempotent retry policy, per-backend circuit breaker, HTTP adapter, and persistent `StdioChildAdapter` worker pool. |
| **`mcp-server`** | [`crates/mcp-server`](crates/mcp-server) | Concurrent stdio transport (up to 64 in-flight requests), MCP lifecycle & notification handler, and the `search_tool` / `execute_tool` meta-tool surface. |

---

## 🧪 Verify & Reproduce Everything

Every claim in this repository is backed by automated tests and a CI verification script:

```bash
# 1. Run all 54 unit, security, and stdio integration tests
cargo test --workspace --locked

# 2. Run strict Clippy lints across all workspace crates
cargo clippy --workspace --all-targets --locked -- -D warnings

# 3. Verify that every audit claim links to real tests, files, and benchmark artifacts
python3 tools/verify_audit_evidence.py

# 4. Reproduce the multi-baseline & micro-benchmark suite
source tools/bench_env.sh
python3 benchmarks/suite_skeptical_gaps.py
python3 tools/analyze_benchmark.py benches/results/skeptical_gaps_metrics.json
```

---

## 📚 Documentation Map

- **[Comprehensive Real-World E2E Benchmark Report](docs/reports/COMPREHENSIVE_E2E_REPORT.md)** — Empirical end-to-end evaluation covering Claude Code + Ollama (`gemma4:e4b`), official `@modelcontextprotocol/server-filesystem` aggregation, zero-trust policy & secret redaction, schema quarantine, fault isolation, and official MCP Inspector conformance.
- **[System Architecture & Developer Guide](docs/ARCHITECTURE.md)** — End-to-end sequence diagrams, crate internals, BM25 scoring weights, security pipeline, and manifest schema reference.
- **[Multi-Baseline & Latency-Budget Benchmark Report](docs/reports/BENCHMARK_REPORT.md)** — Full `B0–B3 + P` evaluation tables, Wilson 95% CIs, paired McNemar significance tests, latency budgets, and methodology caveats.
- **[Threat Model & Trust Boundaries](docs/THREAT_MODEL.md)** — Detailed analysis of threat actors (`A1–A5`), mitigations, residual risks, and `mcp_audit` telemetry guarantees.
- **[Production Readiness Audit & Evidence Ledger](docs/reports/PRODUCTION_READINESS_AUDIT.md)** — CI-enforced traceability matrix linking every blocker (`B1–B6`) and skeptical gap (`G1–G6`) to specific Rust tests and artifacts.
- **[Skeptical Gaps Resolution Plan](docs/SKEPTICAL_GAPS_RESOLUTION_PLAN.md)** — Deep dive into how benchmark methodology, retrieval recall, process pooling, and security hardening were engineered and verified.
- **[Original Phased Engineering Plan](docs/mcp_proxy_plan.md)** — Initial design blueprint and phased roadmap.

---

## 🤝 Contributing, Security & License

- **Contributing:** Contributions, backend adapters, and benchmark expansions are welcome! Please read **[`CONTRIBUTING.md`](CONTRIBUTING.md)** and our **[`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md)** before opening a pull request.
- **Security Policy:** To report a security vulnerability privately, please follow the instructions in **[`SECURITY.md`](SECURITY.md)**.
- **Release History:** See **[`CHANGELOG.md`](CHANGELOG.md)** for versioned release notes.
- **License:** Licensed under the **[Apache License, Version 2.0](LICENSE)**.
