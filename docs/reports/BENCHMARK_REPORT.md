# Edge MCP Proxy: Multi-Baseline & Latency-Budget Benchmark Report

**Date:** 2026-11-04  
**Reproducible Artifacts:** [`benches/results/skeptical_gaps_metrics.json`](../../benches/results/skeptical_gaps_metrics.json) (`gemma4:e4b`, G1-G4), [`benches/results/skeptical_gaps_metrics_12b.json`](../../benches/results/skeptical_gaps_metrics_12b.json) (`gemma4:12b`, G1/G2), and [`benches/results/skeptical_gaps_metrics_gpt41_mini.json`](../../benches/results/skeptical_gaps_metrics_gpt41_mini.json) (`openai/gpt-4.1-mini` via OpenRouter, G1/G2), [`benches/results/skeptical_gaps_metrics_gemma4_26b.json`](../../benches/results/skeptical_gaps_metrics_gemma4_26b.json) (`google/gemma-4-26b-a4b-it`, G1/G2, added 2026-12-17) and [`benches/results/skeptical_gaps_metrics_qwen35_9b.json`](../../benches/results/skeptical_gaps_metrics_qwen35_9b.json) (`qwen/qwen3.5-9b`, G1/G2, added 2026-12-18)  
**Reproduction Commands** (after `source tools/bench_env.sh`):  
`python3 benchmarks/suite_skeptical_gaps.py` (all of G1-G4, default model and 10 sampled tasks)  
`BENCH_ONLY_G1=1 BENCH_TASKS=100 BENCH_MODEL=gemma4:e4b python3 benchmarks/suite_skeptical_gaps.py`  
`BENCH_ONLY_G1=1 BENCH_TASKS=50 BENCH_MODEL=gemma4:12b BENCH_OUT=benches/results/skeptical_gaps_metrics_12b.json python3 benchmarks/suite_skeptical_gaps.py`  
`BENCH_ONLY_G1=1 BENCH_TASKS=50 BENCH_PROVIDER=openrouter BENCH_MODEL=openai/gpt-4.1-mini BENCH_OUT=benches/results/skeptical_gaps_metrics_gpt41_mini.json python3 benchmarks/suite_skeptical_gaps.py`  
`BENCH_ONLY_G1=1 BENCH_TASKS=100 BENCH_PROVIDER=openrouter BENCH_MODEL=google/gemma-4-26b-a4b-it BENCH_OUT=benches/results/skeptical_gaps_metrics_gemma4_26b.json python3 benchmarks/suite_skeptical_gaps.py`  
`BENCH_ONLY_G1=1 BENCH_TASKS=100 BENCH_PROVIDER=openrouter BENCH_MODEL=qwen/qwen3.5-9b BENCH_OUT=benches/results/skeptical_gaps_metrics_qwen35_9b.json python3 benchmarks/suite_skeptical_gaps.py`  
`python3 tools/analyze_benchmark.py <metrics.json>` (confidence intervals and paired tests)

---

## 1. Value Proposition (what the evidence supports)

Replacing hundreds of raw tool definitions in the prompt with two meta-tools (`search_tool` and `execute_tool`) cuts upfront context from `15,005` tokens (100 tools) or `162,681` tokens (1,000 tools) to about `106`.

In the head-to-head below across **two local Ollama models (`gemma4:e4b`, `gemma4:12b`) and one commercial frontier model (`openai/gpt-4.1-mini` via OpenRouter)** (thinking disabled, **the model writes its own search query**):
- On **local models (`e4b` and `12b`)**, the proxy beats a 100-tool full dump (`B0`) on capability accuracy with high statistical significance (paired exact McNemar, `p=0.0002` on `gemma4:e4b`, `p=0.008` on `gemma4:12b`), while using ~78% fewer tokens and running 3.1x–3.8x faster.
- On **frontier `openai/gpt-4.1-mini`**, long-context degradation in `B0` is smaller (`84.6%` capability accuracy), so the proxy's `+7.7 pp` accuracy edge (`92.3%` vs `84.6%`, `98.1%` vs `84.6%` domain accuracy, `p=0.388` at $N=52$) is not statistically significant on sample size alone — **but the proxy cuts per-task API token cost by `81.0%` (`5,565` $\rightarrow$ `1,056` tokens) and cuts `p95` tail latency by `2.7×` (`16.01s` $\rightarrow$ `5.95s`)**.

**What this benchmark does not show:** an advantage of the proxy over the other retrieval approaches.
- vs **B1** (pre-retrieved top-5): not significantly different on either model.
- vs **B3** (category menu): B3 is better on `e4b` (`p=0.039`) but spends about 2.3x the tokens; not significant on `12b`.
- vs **B2** (client search): the proxy is far better on `e4b` (`p<0.001`) and indistinguishable on `12b`. B2 and P share the same retrieval and differ in the schema format shown to the model (unminified vs compact) and in prompt wording, so the cause of the `e4b` gap is **not isolated**.

The proxy's distinguishing value is the server-side layer none of the other conditions have: canonical command allowlisting, schema validation, rate limiting, secret redaction and a persistent process pool (sections 3 and 5). That layer is not scored by these tasks.

---

## 2. Headline Comparison Across 5 Conditions (G1 & G2)

<p align="center">
  <img src="../assets/mcp-infundo-benchmarks.svg" alt="mcp-infundo Empirical Benchmark Suite — Capability Accuracy, Token & Latency Compression, BM25 Recall@k, and Warm Process Pool" width="100%" />
</p>

Local Ollama, temperature `0.0`, seed `42`, **thinking disabled** (`think: false`), one run per condition (at temperature 0 repeated runs are near-identical; B0 and B1 reproduced exactly across two passes). Tasks: 2 real `@modelcontextprotocol/server-filesystem` tasks plus seeded samples of the 1,000-case corpus stratified by variant. Artifacts generated at commit `7a165af` by [`suite_skeptical_gaps.py`](../../benchmarks/suite_skeptical_gaps.py) and summarized by [`analyze_benchmark.py`](../../tools/analyze_benchmark.py).

### `gemma4:e4b` ($N=102$ tasks)

| Cond. | Description | Calls/task | Tokens/task (mean / p50 / p95) | Latency ms (mean / p50 / p95) | Capability acc. [95% CI] | Exact acc. [95% CI] | Empty LLM replies |
| :--- | :--- | :---: | :---: | :---: | :---: | :---: | :---: |
| **B0** | 100-tool full schema dump (incl. target + sibling variants) | 1.00 | 5,923.1 / 5,908 / 6,125 | 17,567.8 / 17,305.5 / 19,878.3 | 65.7% [56, 74] | 20.6% [14, 29] | 7 |
| **B1** | Top-5 schemas pre-retrieved and injected (1 call) | 1.00 | 1,141.3 / 1,130 / 1,276 | 4,988.1 / 4,915.0 / 6,941.3 | 81.4% [73, 88] | 34.3% [26, 44] | 0 |
| **B2** | Client-side search; model writes query; unminified schemas (2 calls) | 2.00 | 1,150.5 / 1,128 / 1,267 | 4,617.6 / 4,367.8 / 5,661.0 | 58.8% [49, 68] | 24.5% [17, 34] | 0 |
| **B3** | Category menu, then full category listing (2 calls) | 2.00 | 3,048.0 / 3,084 / 3,596 | 9,934.3 / 9,663.2 / 11,794.0 | 97.1% [92, 99] | 41.2% [32, 51] | 0 |
| **P** | **Edge MCP Proxy**: model writes `search_tool` query; compact schemas; `execute_tool` (2 calls) | 1.99 | 1,305.6 / 1,309 / 1,406 | 5,556.8 / 5,554.7 / 6,187.7 | 89.2% [82, 94] | 37.3% [28, 47] | 0 |

### `gemma4:12b` ($N=52$ tasks)

| Cond. | Description | Calls/task | Tokens/task (mean / p50 / p95) | Latency ms (mean / p50 / p95) | Capability acc. [95% CI] | Exact acc. [95% CI] | Empty LLM replies |
| :--- | :--- | :---: | :---: | :---: | :---: | :---: | :---: |
| **B0** | 100-tool full schema dump (incl. target + sibling variants) | 1.00 | 5,904.0 / 5,879 / 6,120 | 45,461.0 / 44,527.3 / 48,182.4 | 71.2% [58, 82] | 25.0% [15, 38] | 12 |
| **B1** | Top-5 schemas pre-retrieved and injected (1 call) | 1.00 | 1,101.4 / 1,084 / 1,247 | 9,893.6 / 10,141.5 / 11,991.2 | 90.4% [79, 96] | 44.2% [32, 58] | 0 |
| **B2** | Client-side search; model writes query; unminified schemas (2 calls) | 2.00 | 1,175.4 / 1,142 / 1,310 | 10,307.4 / 9,756.4 / 12,955.7 | 98.1% [90, 100] | 51.9% [39, 65] | 0 |
| **B3** | Category menu, then full category listing (2 calls) | 2.00 | 3,023.8 / 2,990 / 3,625 | 24,205.8 / 23,966.8 / 28,970.2 | 94.2% [84, 98] | 38.5% [26, 52] | 0 |
| **P** | **Edge MCP Proxy**: model writes `search_tool` query; compact schemas; `execute_tool` (2 calls) | 2.00 | 1,335.7 / 1,318 / 1,440 | 11,883.8 / 11,752.0 / 13,081.5 | 94.2% [84, 98] | 50.0% [37, 63] | 0 |

### `openai/gpt-4.1-mini` via OpenRouter ($N=52$ tasks)

| Cond. | Description | Calls/task | Tokens/task (mean / p50 / p95) | Latency ms (mean / p50 / p95) | Capability acc. [95% CI] | Exact acc. [95% CI] | Empty LLM replies |
| :--- | :--- | :---: | :---: | :---: | :---: | :---: | :---: |
| **B0** | 100-tool full schema dump (incl. target + sibling variants) | 1.00 | 5,564.8 / 5,551 / 5,776 | 5,412.0 / 4,303.6 / 16,011.5 | 84.6% [72, 92] | 36.5% [25, 50] | 0 |
| **B1** | Top-5 schemas pre-retrieved and injected (1 call) | 1.00 | 874.5 / 845 / 1,018 | 2,764.6 / 2,273.2 / 3,434.2 | 92.3% [82, 97] | 38.5% [26, 52] | 0 |
| **B2** | Client-side search; model writes query; unminified schemas (2 calls) | 2.00 | 1,038.7 / 1,025 / 1,137 | 4,328.0 / 4,021.7 / 7,240.6 | 94.2% [84, 98] | 44.2% [32, 58] | 0 |
| **B3** | Category menu, then full category listing (2 calls) | 2.00 | 2,694.4 / 2,714 / 3,195 | 4,606.2 / 4,384.8 / 6,148.7 | 98.1% [90, 100] | 38.5% [26, 52] | 0 |
| **P** | **Edge MCP Proxy**: model writes `search_tool` query; compact schemas; `execute_tool` (2 calls) | 2.00 | 1,056.4 / 1,047 / 1,128 | 4,357.8 / 4,107.7 / 5,953.5 | 92.3% [82, 97] | 42.3% [30, 56] | 0 |

### Paired significance (exact McNemar, proxy `P` vs each other condition)

Each cell is *P-only correct / other-only correct*, with the two-sided exact p-value. Bold = $p<0.05$.

| Metric | Model | vs B0 | vs B1 | vs B2 | vs B3 |
| :--- | :--- | :---: | :---: | :---: | :---: |
| Capability | `e4b` | **32 / 8 (p<0.001)** | 19 / 11 (p=0.200) | **32 / 1 (p<0.001)** | **2 / 10 (p=0.039)** |
| Capability | `12b` | **15 / 3 (p=0.008)** | 5 / 3 (p=0.727) | 1 / 3 (p=0.625) | 3 / 3 (p=1.000) |
| Capability | `gpt-4.1-mini` | 8 / 4 (p=0.388) | 4 / 4 (p=1.000) | 1 / 2 (p=1.000) | 0 / 3 (p=0.250) |
| Exact id | `e4b` | **23 / 6 (p=0.002)** | 12 / 9 (p=0.664) | **14 / 1 (p<0.001)** | 14 / 18 (p=0.597) |
| Exact id | `12b` | **14 / 1 (p<0.001)** | 6 / 3 (p=0.508) | 5 / 6 (p=1.000) | 9 / 3 (p=0.146) |
| Exact id | `gpt-4.1-mini` | 8 / 5 (p=0.581) | 8 / 6 (p=0.791) | 3 / 4 (p=1.000) | 6 / 4 (p=0.754) |

**How to read this**
- **Robust:** retrieval-style conditions beat the full dump (B0) on both models, and the proxy beats B0 significantly on capability and on exact id.
- **Not distinguishable:** P vs B1 on both models; P vs B2 and P vs B3 on `12b`. The $N=52$ run has wide intervals (about $\pm 10$ points); do not infer a ranking.
- **Capability accuracy is the primary metric.** Task intents (for example `"perform read on filesystem"`) do not name a variant and each synthetic capability has 5 near-identical variants (`_v1`, `_v2`, `_batch`, `_stream`, `_async`), so exact tool-id accuracy is under-determined for every condition.
- **Scoring rule (all conditions):** the tool id the *model* names (a parsed JSON `tool_id`, else the earliest known tool id in its reply). No fallback to the answer key or the top search hit.

### Query writing (G3 concern, now actually tested)

In B2 and P the model writes the search query itself (strict JSON prompt with one example; validated with [`diagnose_turn1.py`](../../tools/diagnose_turn1.py)). A task where the model writes no usable query counts as a failure with no fallback to the raw task text.

| Model | Condition | Queries written | Model's query had the right capability in top 5 |
| :--- | :--- | :---: | :---: |
| `e4b` | B2 | 102 / 102 | 102 / 102 |
| `e4b` | P | 101 / 102 | 101 / 101 |
| `12b` | B2 | 52 / 52 | 52 / 52 |
| `12b` | P | 52 / 52 | 50 / 52 |
| `gpt-4.1-mini` | B2 | 52 / 52 | 49 / 52 |
| `gpt-4.1-mini` | P | 52 / 52 | 48 / 52 |

On these templated intents, search quality is not the bottleneck: when a query is written it nearly always retrieves the right capability. The one miss on `e4b` is a model-side failure: with the `search_tool` prompt it invented a nonexistent `read_file_tool` and tried to call it directly on an explicit-path request (the same model wrote a normal query under the `client_search` wording, and `12b` wrote a normal query under both).

### Known limitations of this benchmark (read before citing)

1. **Corpus and queries are synthetic.** 5 near-identical variants per capability, templated intents drawn from the same taxonomy as the tool names, so query writing is easy here. Only two real tools (filesystem) are involved. This does not measure free-form, human-written requests.
2. **Two small local models, one run each, no hosted frontier model.** Tool parameters for executed tasks come from the test case, not from the model.
3. **B2 vs P is confounded** (schema format and prompt wording both differ); see section 1.
4. **B0 residual empty replies:** 7 of 102 (`e4b`) and 12 of 52 (`12b`) B0 replies had empty visible text and were scored as no answer. This affects only B0 (long prompt) and slightly understates it.
5. **B0 is a 100-tool dump,** because a 1,000-tool dump (about 160k tokens) is infeasible.
6. **Tool-calling support differs by model:** in the diagnostic, Ollama native tool calling worked for `e4b` (8/8) but mostly failed for `12b` (2/8); this benchmark uses JSON-in-text, not native tool calls.

### Harness history (earlier numbers are superseded and must not be cited)

(a) B0's context did not contain the target tool; (b) `P` and `B3` fell back to the answer key when the model named nothing; (c) the seed was never applied (typo `" seed"`); (d) task sampling aliased with the 5-variant cycle (all tasks expected `_v1`) and B2 listed hits in manifest order; (e) B3 showed only 25 of 100 tools in the category and parsed categories by substring, falling back to reasoning text; (f) B0 lacked the target's sibling variants, inflating its exact-id accuracy; (g) the models' hidden *thinking* channel consumed the token budget, leaving visible replies empty so that scoring ran on reasoning text (95 of 102 B0 replies on `e4b`); (h) the first-turn prompt of B2 and P did not elicit a search query (0 of 8 usable in [`diagnose_turn1.py`](../../tools/diagnose_turn1.py)), and the harness ignored the model's reply and searched with the raw task text, so query writing was never tested. All fixed; thinking is disabled (`BENCH_THINK=1` re-enables it).

---

## 3. Latency Budget Breakdown per Task (G2)

End-to-end task time is dominated by LLM inference, not proxy overhead.

### `gemma4:e4b`

| Cond. | LLM inference (ms) | Search (ms) | Policy + backend exec (ms) | Total mean (ms) | Non-LLM share |
| :--- | :---: | :---: | :---: | :---: | :---: |
| **B0** | 17,567.8 | 0.00 | 0.00 | 17,567.8 | 0.00% |
| **B1** | 4,986.7 | 1.40 | 0.00 | 4,988.1 | 0.03% |
| **B2** | 4,616.9 | 0.64 | 0.00 | 4,617.6 | 0.01% |
| **B3** | 9,934.3 | 0.00 | 0.00 | 9,934.3 | 0.00% |
| **P** | 5,555.1 | 0.62 | 1.16 | 5,556.8 | 0.03% |

### `gemma4:12b`

| Cond. | LLM inference (ms) | Search (ms) | Policy + backend exec (ms) | Total mean (ms) | Non-LLM share |
| :--- | :---: | :---: | :---: | :---: | :---: |
| **B0** | 45,461.0 | 0.00 | 0.00 | 45,461.0 | 0.00% |
| **B1** | 9,892.2 | 1.44 | 0.00 | 9,893.6 | 0.01% |
| **B2** | 10,306.8 | 0.60 | 0.00 | 10,307.4 | 0.01% |
| **B3** | 24,205.8 | 0.00 | 0.00 | 24,205.8 | 0.00% |
| **P** | 11,880.3 | 0.60 | 2.97 | 11,883.8 | 0.03% |

The policy-plus-backend figure for `P` is the policy check plus the real backend execution, which only `P` performs.

---

## 4. Retrieval Quality & Search Miss Rate ($N = 200$ Tasks, G3)

Evaluated across 200 tasks against the 1,000-tool registry using BM25 + field weighting + query normalization + synonym expansion ([`crates/mcp-registry/src/index.rs`](../../crates/mcp-registry/src/index.rs)):

| Top-$k$ Cutoff | Exact Tool-ID Recall (%) | 95% Wilson CI (Recall) | Search Miss Rate (%) | 95% Wilson CI (Miss Rate) | Exit Criterion Target |
| :--- | :---: | :---: | :---: | :---: | :---: |
| **$k = 1$** | 37.5% | `[31.09%, 44.39%]` | 62.5% | `[55.61%, 68.91%]` | — |
| **$k = 3$** | 60.5% | `[53.59%, 67.02%]` | 39.5% | `[32.98%, 46.41%]` | — |
| **$k = 5$ (default)** | **99.0%** | `[96.43%, 99.73%]` | **1.0%** | `[0.27%, 3.57%]` | **$\le 5.0\%$ Miss Rate (PASS)** |
| **$k = 10$** | **100.0%** | `[98.12%, 100.0%]` | **0.0%** | `[0.00%, 1.88%]` | — |

- **Caveat on the miss rate:** the 200 queries are templated (for example `"filesystem read"`) and come from the same taxonomy as the tool names, and every capability has exactly 5 variants. Recall at $k=5$ therefore largely reflects "the right capability group was returned". Exact recall at $k=1$ and $k=3$ (37.5% and 60.5%) shows how ambiguous the variants are. This does not yet measure retrieval on free-form, human-written queries.
- **Search Traversal Latency ($N=200$ over 1,000 tools):** `0.652 ms` mean, `0.361 ms` median (p50), `1.405 ms` p95.
- **Recoverable Failure Hints:** Calling `execute_tool` with an alias or hallucinated ID (e.g., `read_text_file`) returns `isError: true` with closest tool ID suggestions (`["filesystem_read_v1", ...]`).

---

## 5. Persistent Backend Process Pool vs. Cold Spawn (G4)

Measured against the official Node.js `@modelcontextprotocol/server-filesystem` backend over `stdio` ([`crates/mcp-dispatch/src/stdio_child.rs`](../../crates/mcp-dispatch/src/stdio_child.rs)):

| Dispatch Mode | Sample Size | Mean Latency (ms) | Median p50 (ms) | p95 Latency (ms) | Meets `< 20 ms` Steady-State SLO? | Speedup |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: |
| **Cold Spawn + MCP `initialize`** | 1 (single call) | 79.26 ms | 79.26 ms | 79.26 ms | N/A (first call) | 1.0× |
| **Warm Pooled Worker (`StdioChildAdapter`)** | 20 | **0.35 ms** | **0.275 ms** | **0.923 ms** | **Yes (`0.923 ms < 20 ms`)** | **224.3×** |
