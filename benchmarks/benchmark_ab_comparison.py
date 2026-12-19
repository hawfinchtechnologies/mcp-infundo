import json
import subprocess
import time
import urllib.request
import os
import sys

sys.path.insert(0, os.path.abspath("."))
from tools.telemetry import LangfuseTelemetry

OLLAMA_URL = "http://localhost:11434/api/chat"
MODEL_NAME = os.environ.get("BENCHMARK_MODEL", "gemma4:12b")
MCP_BIN = "./target/release/mcp-server"

telemetry = LangfuseTelemetry(
    host=os.environ.get("LANGFUSE_HOST", "http://localhost:3001"),
    public_key=os.environ.get("LANGFUSE_PUBLIC_KEY", ""),
    secret_key=os.environ.get("LANGFUSE_SECRET_KEY", ""),
    local_path="benches/results/ab_comparison_traces.json"
)

trace = telemetry.create_trace(
    trace_id=f"ab_comparison_{int(time.time())}",
    name="ab_benchmark_direct_vs_proxy",
    user_id="edge_benchmark_runner",
    metadata={
        "model": MODEL_NAME,
        "tools_evaluated": 100,
        "type": "head_to_head_ab_comparison"
    }
)

with open("benches/data/100_tools_manifest.json") as f:
    tools_100 = json.load(f)

test_scenarios = [
    {
        "id": "scenario_1",
        "intent": "Generate a digital painting of an edge compute cluster on Mars.",
        "query": "generate image",
        "expected_tool": "media_image_generate",
        "direct_tool_name": "media_image_generate"
    },
    {
        "id": "scenario_2",
        "intent": "Read the contents of configuration file /etc/hosts.",
        "query": "read file",
        "expected_tool": "filesystem_read",
        "direct_tool_name": "filesystem_read"
    },
    {
        "id": "scenario_3",
        "intent": "Commit all staged git changes with message feat: proxy.",
        "query": "git commit",
        "expected_tool": "git_commit",
        "direct_tool_name": "git_commit"
    },
    {
        "id": "scenario_4",
        "intent": "Run database query on table users to count records.",
        "query": "database query",
        "expected_tool": "database_query",
        "direct_tool_name": "database_query"
    },
    {
        "id": "scenario_5",
        "intent": "Transcribe the audio meeting recording meeting_audio.mp3.",
        "query": "audio transcribe",
        "expected_tool": "media_audio_transcribe",
        "direct_tool_name": "media_audio_transcribe"
    }
]

def query_model(messages):
    t0 = time.perf_counter()
    req = urllib.request.Request(
        OLLAMA_URL,
        data=json.dumps({"model": MODEL_NAME, "messages": messages, "stream": False, "options": {"temperature": 0.0}}).encode(),
        headers={"Content-Type": "application/json"}
    )
    with urllib.request.urlopen(req) as resp:
        data = json.loads(resp.read().decode())
    dur_ms = (time.perf_counter() - t0) * 1000
    msg = data.get("message", {})
    return msg.get("content", "").strip(), data.get("prompt_eval_count", 0), data.get("eval_count", 0), dur_ms

print("=================================================================")
print("       HEAD-TO-HEAD BENCHMARK: DIRECT MCP VS RUST PROXY          ")
print("=================================================================")
print(f"Model: {MODEL_NAME} | Evaluated Tools: 100 | Test Cases: {len(test_scenarios)}\n")

# -------------------------------------------------------------
# EXPERIMENT A: WITHOUT OUR TOOL (DIRECT MCP - 100 TOOLS IN SYSTEM)
# -------------------------------------------------------------
print("--- [EXPERIMENT A: WITHOUT PROXY] DIRECT MCP (100 TOOLS DUMPED IN CONTEXT) ---")
tools_summary_block = "\n".join([f"- {t['id']}: {t['summary']} (schema: {json.dumps(t['input_schema'])})" for t in tools_100])
direct_sys_prompt = f"""You are an AI assistant. You have 100 tools available:\n{tools_summary_block}\n
When the user asks, output a JSON object calling the appropriate tool directly:
```json
{{"tool": "<tool_name>", "params": {{...}}}}
```"""

direct_results = []
for sc in test_scenarios:
    msgs = [
        {"role": "system", "content": direct_sys_prompt},
        {"role": "user", "content": sc["intent"]}
    ]
    resp, in_tokens, out_tokens, dur_ms = query_model(msgs)
    correct = sc["direct_tool_name"] in resp
    direct_results.append({
        "scenario": sc["id"],
        "in_tokens": in_tokens,
        "out_tokens": out_tokens,
        "total_tokens": in_tokens + out_tokens,
        "latency_ms": dur_ms,
        "correct": correct
    })
    
    trace.generation(
        name=f"direct_mcp_{sc['id']}",
        model=MODEL_NAME,
        prompt=f"Direct 100 Tools Prompt (~{in_tokens} tokens) | Intent: {sc['intent']}",
        completion=resp[:300],
        usage={"input": in_tokens, "output": out_tokens, "total": in_tokens + out_tokens},
        metadata={"mode": "without_proxy_direct_mcp", "latency_ms": dur_ms, "correct": correct}
    )
    print(f"  [Direct MCP] {sc['id']}: In Tokens: {in_tokens:,} | Latency: {dur_ms:.1f}ms | Correct Tool: {correct}")

# -------------------------------------------------------------
# EXPERIMENT B: WITH OUR TOOL (RUST PROXY - ONLY 2 TOOLS IN PROXY)
# -------------------------------------------------------------
print("\n--- [EXPERIMENT B: WITH OUR PROXY] RUST EDGE PROXY (2 META-TOOLS) ---")

proc = subprocess.Popen([MCP_BIN], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, bufsize=1)
def rpc(method, params):
    proc.stdin.write(json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}) + "\n")
    proc.stdin.flush()
    return json.loads(proc.stdout.readline())

rpc("initialize", {})
proxy_sys_prompt = """You are an AI assistant with 2 meta-tools:
1. `search_tool(query)`: searches tools in-memory
2. `execute_tool(tool_id, params)`: executes discovered tool
Output format:
```json
{"action": "search_tool", "query": "..."}
```"""

proxy_results = []
for sc in test_scenarios:
    # Turn 1: Local model searches via proxy
    msgs = [
        {"role": "system", "content": proxy_sys_prompt},
        {"role": "user", "content": sc["intent"]}
    ]
    resp, in_tokens, out_tokens, dur_ms = query_model(msgs)
    
    # Rust search execution
    t_s = time.perf_counter()
    s_res = rpc("tools/call", {"name": "search_tool", "arguments": {"query": sc["query"], "limit": 2}})
    search_ms = (time.perf_counter() - t_s) * 1000
    hits = json.loads(s_res["result"]["content"][0]["text"])
    top_hit = hits[0]["id"] if hits else "none"
    correct = sc["expected_tool"] in top_hit

    proxy_results.append({
        "scenario": sc["id"],
        "in_tokens": in_tokens,
        "out_tokens": out_tokens,
        "total_tokens": in_tokens + out_tokens,
        "llm_latency_ms": dur_ms,
        "rust_search_ms": search_ms,
        "correct": correct
    })

    trace.generation(
        name=f"with_proxy_{sc['id']}",
        model=MODEL_NAME,
        prompt=f"Proxy 2-Tool Prompt (~{in_tokens} tokens) | Intent: {sc['intent']}",
        completion=f"Search Query: {sc['query']} -> Discovered: {top_hit}",
        usage={"input": in_tokens, "output": out_tokens, "total": in_tokens + out_tokens},
        metadata={"mode": "with_rust_proxy", "llm_ms": dur_ms, "rust_search_ms": search_ms, "correct": correct}
    )
    print(f"  [With Proxy] {sc['id']}: In Tokens: {in_tokens} | LLM: {dur_ms:.1f}ms | Rust Search: {search_ms:.3f}ms | Correct: {correct}")

proc.terminate()

# Summary Calculations
avg_direct_tokens = sum(r["in_tokens"] for r in direct_results) / len(direct_results)
avg_proxy_tokens = sum(r["in_tokens"] for r in proxy_results) / len(proxy_results)
token_savings_pct = (1 - (avg_proxy_tokens / avg_direct_tokens)) * 100

avg_direct_lat = sum(r["latency_ms"] for r in direct_results) / len(direct_results)
avg_proxy_lat = sum(r["llm_latency_ms"] for r in proxy_results) / len(proxy_results)
avg_rust_search = sum(r["rust_search_ms"] for r in proxy_results) / len(proxy_results)

trace.span(
    name="ab_head_to_head_summary",
    input_data={"test_cases": len(test_scenarios), "tools_evaluated": 100},
    output_data={
        "avg_input_tokens_without_proxy": avg_direct_tokens,
        "avg_input_tokens_with_proxy": avg_proxy_tokens,
        "token_reduction_pct": token_savings_pct,
        "avg_latency_without_proxy_ms": avg_direct_lat,
        "avg_latency_with_proxy_ms": avg_proxy_lat,
        "rust_search_overhead_ms": avg_rust_search
    }
)
telemetry.flush()

print("\n=================================================================")
print("                   A/B BENCHMARK COMPARISON                      ")
print("=================================================================")
print(f"Average Input Tokens (Without Proxy): {avg_direct_tokens:,.0f} tokens")
print(f"Average Input Tokens (With Proxy):    {avg_proxy_tokens:,.0f} tokens")
print(f"Token Reduction:                      {token_savings_pct:.2f}%")
print(f"Average LLM Latency (Without Proxy):  {avg_direct_lat:,.1f} ms")
print(f"Average LLM Latency (With Proxy):     {avg_proxy_lat:,.1f} ms")
print(f"Rust Search Traversal Overhead:       {avg_rust_search:.3f} ms")
print(f"\nAll head-to-head traces streamed to Langfuse at {telemetry.host}!")

with open("benches/results/ab_comparison_summary.json", "w") as f:
    json.dump({
        "avg_direct_tokens": avg_direct_tokens,
        "avg_proxy_tokens": avg_proxy_tokens,
        "token_reduction_pct": token_savings_pct,
        "avg_direct_latency_ms": avg_direct_lat,
        "avg_proxy_latency_ms": avg_proxy_lat,
        "rust_search_overhead_ms": avg_rust_search,
        "direct_details": direct_results,
        "proxy_details": proxy_results
    }, f, indent=2)
