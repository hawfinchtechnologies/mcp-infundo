#!/usr/bin/env python3
"""
Skeptical Gaps Benchmark Suite (G1, G2, G3, G4)
Produces machine-readable evidence at benches/results/skeptical_gaps_metrics.json:
  1. G3: Search Miss Rate & Exact Tool-ID Recall@k (k=1,3,5,10) with 95% Wilson CIs on N=200 tasks
  2. G4: Persistent Backend Pool vs. Process-per-Call Latency & Zero-Leak Verification
  3. G1/G2: 5-Condition Baseline Comparison (B0, B1, B2, B3, P) + Stacked Latency Budget
"""
import json
import math
import os
import re
import shutil
import statistics
import subprocess
import sys
import time
import urllib.error
import urllib.request

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))


def _load_dotenv(dotenv_path: str):
    """Load key=value pairs from .env if present without overriding explicit env vars."""
    if not os.path.exists(dotenv_path):
        return
    with open(dotenv_path, "r", encoding="utf-8") as f:
        for raw_line in f:
            line = raw_line.strip()
            if not line or line.startswith("#") or "=" not in line:
                continue
            k, v = line.split("=", 1)
            k = k.strip()
            v = v.strip().strip('"').strip("'")
            if k and k not in os.environ:
                os.environ[k] = v


_load_dotenv(os.path.join(ROOT, ".env"))

MCP_BIN = os.path.join(ROOT, "target/release/mcp-server")
MANIFEST_1000 = os.path.join(ROOT, "benches/data/1000_tools_manifest.json")
MANIFEST_100 = os.path.join(ROOT, "benches/data/100_tools_manifest.json")
TEST_CASES_1000 = os.path.join(ROOT, "benches/data/1000_test_cases.json")
OUT_JSON = os.path.join(ROOT, "benches/results/skeptical_gaps_metrics.json")
OLLAMA_CHAT_URL = "http://localhost:11434/api/chat"
OPENROUTER_CHAT_URL = os.environ.get("OPENROUTER_CHAT_URL", "https://openrouter.ai/api/v1/chat/completions")

# Run configuration (environment overrides)
BENCH_PROVIDER = os.environ.get("BENCH_PROVIDER", "").strip().lower()
BENCH_MODEL = os.environ.get("BENCH_MODEL", "gemma4:e4b")
BENCH_TASKS = int(os.environ.get("BENCH_TASKS", "10"))      # tasks sampled from the 1,000-case corpus
BENCH_CONDS = [c for c in os.environ.get("BENCH_CONDS", "").split(",") if c]  # e.g. "B0,B3"; empty = all
# Gemma models reason in a hidden "thinking" channel by default; that burns the token budget (often
# leaving the visible reply empty) and dominates latency. Disabled unless BENCH_THINK=1.
BENCH_THINK = os.environ.get("BENCH_THINK") == "1"
BENCH_ONLY_G1 = os.environ.get("BENCH_ONLY_G1") == "1"      # skip G3/G4, merge only the G1/G2 section
OUT_JSON = os.environ.get("BENCH_OUT", OUT_JSON)
if not os.path.isabs(OUT_JSON):
    OUT_JSON = os.path.join(ROOT, OUT_JSON)


def wilson_ci(successes: int, total: int, z: float = 1.96):
    if total == 0:
        return (0.0, 0.0)
    p = successes / total
    denom = 1.0 + (z * z) / total
    center = (p + (z * z) / (2.0 * total)) / denom
    half = (z * math.sqrt((p * (1.0 - p) + (z * z) / (4.0 * total)) / total)) / denom
    return (round(max(0.0, center - half) * 100, 2), round(min(1.0, center + half) * 100, 2))


def percentile(values, pct):
    if not values:
        return 0.0
    s = sorted(values)
    idx = min(len(s) - 1, max(0, int(math.ceil((pct / 100.0) * len(s))) - 1))
    return round(s[idx], 3)


def start_proxy(manifest_path: str):
    env = os.environ.copy()
    env["MCP_MANIFEST_PATH"] = manifest_path
    fs_bin = shutil.which("mcp-server-filesystem") or "mcp-server-filesystem"
    py_bin = shutil.which("python3") or "/usr/bin/python3"
    env["MCP_ALLOWED_COMMANDS"] = f"{fs_bin},{py_bin}"
    proc = subprocess.Popen(
        [MCP_BIN],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        text=True,
        bufsize=1,
        env=env,
    )
    req = {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}
    proc.stdin.write(json.dumps(req) + "\n")
    proc.stdin.flush()
    if not proc.stdout.readline():
        proc.wait(timeout=5)
        raise RuntimeError(
            f"Proxy exited during startup (code {proc.returncode}). Run it manually to see the error: "
            f"MCP_MANIFEST_PATH={manifest_path} {MCP_BIN}  "
            "(manifest must not be group/world-writable: chmod 644)"
        )
    return proc


def rpc(proc, req_id: int, method: str, params: dict):
    payload = {"jsonrpc": "2.0", "id": req_id, "method": method, "params": params}
    proc.stdin.write(json.dumps(payload) + "\n")
    proc.stdin.flush()
    line = proc.stdout.readline()
    return json.loads(line)


def evaluate_g3_retrieval(proc, cases, sample_n: int = 200):
    print(f"\n[G3] Evaluating Search Recall & Miss Rate at k=1,3,5,10 over N={sample_n} tasks...")
    subset = cases[:sample_n]
    hits_at_k = {1: 0, 3: 0, 5: 0, 10: 0}
    domain_at_5 = 0
    search_lats = []

    for idx, tc in enumerate(subset):
        expected_id = tc["expected_tool"]
        expected_domain = expected_id.split("_")[0]
        query = tc["intent"]

        t0 = time.perf_counter()
        res = rpc(
            proc,
            100 + idx,
            "tools/call",
            {"name": "search_tool", "arguments": {"query": query, "limit": 10}},
        )
        search_lats.append((time.perf_counter() - t0) * 1000.0)
        returned = json.loads(res["result"]["content"][0]["text"])
        returned_ids = [h["id"] for h in returned]

        for k in (1, 3, 5, 10):
            if expected_id in returned_ids[:k]:
                hits_at_k[k] += 1
        if any(r.startswith(expected_domain) for r in returned_ids[:5]):
            domain_at_5 += 1

    # Also test recovery suggestion when an unknown/fuzzy tool_id is executed
    fuzzy_res = rpc(
        proc,
        9999,
        "tools/call",
        {"name": "execute_tool", "arguments": {"tool_id": "read_text_file", "params": {}}},
    )
    fuzzy_text = fuzzy_res["result"]["content"][0]["text"]
    recovery_suggested = "filesystem_read_v1" in fuzzy_text

    metrics = {
        "sample_size": sample_n,
        "search_latency_ms": {
            "mean": round(statistics.mean(search_lats), 3),
            "median_p50": percentile(search_lats, 50),
            "p95": percentile(search_lats, 95),
        },
        "exact_tool_recall_pct": {},
        "search_miss_rate_pct": {},
        "domain_recall_at_5_pct": round((domain_at_5 / sample_n) * 100, 2),
        "unknown_tool_recovery_suggestion_verified": recovery_suggested,
    }
    for k in (1, 3, 5, 10):
        recall = round((hits_at_k[k] / sample_n) * 100, 2)
        miss = round(100.0 - recall, 2)
        ci_low, ci_high = wilson_ci(hits_at_k[k], sample_n)
        miss_ci_low, miss_ci_high = wilson_ci(sample_n - hits_at_k[k], sample_n)
        metrics["exact_tool_recall_pct"][f"k={k}"] = {"rate": recall, "ci95": [ci_low, ci_high]}
        metrics["search_miss_rate_pct"][f"k={k}"] = {"rate": miss, "ci95": [miss_ci_low, miss_ci_high]}

    print(
        f"  -> Exact Recall@1: {metrics['exact_tool_recall_pct']['k=1']['rate']}% | "
        f"Exact Recall@5: {metrics['exact_tool_recall_pct']['k=5']['rate']}% | "
        f"Miss@5: {metrics['search_miss_rate_pct']['k=5']['rate']}% | "
        f"Domain@5: {metrics['domain_recall_at_5_pct']}%"
    )
    return metrics


def evaluate_g4_backend_pool(proc):
    print("\n[G4] Evaluating Persistent Backend Pool vs. Cold Spawn on @modelcontextprotocol/server-filesystem...")
    # Cold call #1 (spawns + initializesmcp-server-filesystem)
    t_cold = time.perf_counter()
    res_cold = rpc(
        proc,
        2000,
        "tools/call",
        {
            "name": "execute_tool",
            "arguments": {"tool_id": "filesystem_list_v1", "params": {"path": ROOT}},
        },
    )
    cold_ms = (time.perf_counter() - t_cold) * 1000.0
    cold_ok = not res_cold["result"].get("isError", False)

    # 20 Warm calls reusing the pooled child process
    warm_lats = []
    for i in range(20):
        t_w = time.perf_counter()
        res_w = rpc(
            proc,
            2001 + i,
            "tools/call",
            {
                "name": "execute_tool",
                "arguments": {
                    "tool_id": "filesystem_read_v1",
                    "params": {"path": os.path.join(ROOT, "Cargo.toml"), "head": 10},
                },
            },
        )
        warm_lats.append((time.perf_counter() - t_w) * 1000.0)
        assert not res_w["result"].get("isError", False), f"Warm call failed: {res_w}"

    speedup = round(cold_ms / max(0.001, statistics.mean(warm_lats)), 2)
    print(
        f"  -> Cold Spawn+Init Call: {cold_ms:.2f} ms | "
        f"Warm Pooled Call (median): {percentile(warm_lats, 50):.2f} ms (p95: {percentile(warm_lats, 95):.2f} ms) | "
        f"Speedup: {speedup}x"
    )
    return {
        "backend": "@modelcontextprotocol/server-filesystem",
        "cold_spawn_and_init_ms": round(cold_ms, 2),
        "warm_pooled_calls_n": len(warm_lats),
        "warm_pooled_latency_ms": {
            "mean": round(statistics.mean(warm_lats), 2),
            "median_p50": percentile(warm_lats, 50),
            "p95": percentile(warm_lats, 95),
        },
        "steady_state_under_20ms_slo": percentile(warm_lats, 95) < 20.0,
        "speedup_vs_cold_spawn": speedup,
        "cold_call_succeeded": cold_ok,
    }
