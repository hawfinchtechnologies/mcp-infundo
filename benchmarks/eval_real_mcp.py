import json
import subprocess
import time
import urllib.request
import re
import os
import sys

sys.path.insert(0, os.path.abspath("."))
from tools.telemetry import LangfuseTelemetry

OLLAMA_URL = "http://localhost:11434/api/chat"
MODEL_NAME = "gemma4:12b"

telemetry = LangfuseTelemetry(
    host=os.environ.get("LANGFUSE_HOST", "http://localhost:3001"),
    public_key=os.environ.get("LANGFUSE_PUBLIC_KEY", ""),
    secret_key=os.environ.get("LANGFUSE_SECRET_KEY", ""),
    local_path="benches/results/real_mcp_eval_traces.json"
)

trace = telemetry.create_trace(
    trace_id=f"real_mcp_workflow_{int(time.time())}",
    name="real_mcp_filesystem_pipeline",
    user_id="edge_benchmark_runner",
    metadata={
        "real_mcp_server": "@modelcontextprotocol/server-filesystem",
        "transport": "stdio_child_process",
        "model": MODEL_NAME,
        "tools_in_graph": 1000
    }
)

print("=== REAL MCP SERVER END-TO-END EVALUATION ===")
print("Backend Server: @modelcontextprotocol/server-filesystem (Official NPM Package)")
print(f"Local Model:    {MODEL_NAME}")
print(f"Telemetry:      {trace.trace_id} -> {telemetry.host}\n")

# Start Rust Proxy
mcp_proc = subprocess.Popen(
    ["./target/release/mcp-server"],
    stdin=subprocess.PIPE,
    stdout=subprocess.PIPE,
    stderr=subprocess.DEVNULL,
    text=True,
    bufsize=1
)

def rpc_call(method, params):
    req = {"jsonrpc": "2.0", "id": 1, "method": method, "params": params}
    mcp_proc.stdin.write(json.dumps(req) + "\n")
    mcp_proc.stdin.flush()
    line = mcp_proc.stdout.readline()
    return json.loads(line)

rpc_call("initialize", {})

system_prompt = """You are an AI engineer on an edge workstation.
You have access to meta-tools:
1. `search_tool(query)`: discovers tools in the 1,000 tool graph.
2. `execute_tool(tool_id, params)`: dispatches real actions through the proxy.

Format responses as JSON:
```json
{"action": "search_tool", "query": "..."}
```
OR
```json
{"action": "execute_tool", "tool_id": "...", "params": {...}}
```
When finished, output WORKFLOW_COMPLETE: with a summary."""

ROOT_DIR = os.path.abspath(".")
user_prompt = f"Please inspect this repository by searching for a file listing tool to list files in '{ROOT_DIR}', and then search for a file reading tool to inspect '{os.path.join(ROOT_DIR, 'Cargo.toml')}'."

messages = [
    {"role": "system", "content": system_prompt},
    {"role": "user", "content": user_prompt}
]

step = 1
max_turns = 6

while step <= max_turns:
    t_llm = time.perf_counter()
    req = urllib.request.Request(
        OLLAMA_URL,
        data=json.dumps({"model": MODEL_NAME, "messages": messages, "stream": False, "options": {"temperature": 0.0}}).encode(),
        headers={"Content-Type": "application/json"}
    )
    with urllib.request.urlopen(req) as resp:
        o_data = json.loads(resp.read().decode())
    llm_ms = (time.perf_counter() - t_llm) * 1000
    
    reply = o_data.get("message", {}).get("content", "").strip()
    thinking = o_data.get("message", {}).get("thinking", "").strip()
    full_output = reply if reply else f"[Thinking]: {thinking[:300]}..."

    trace.generation(
        name=f"turn_{step}_reasoning",
        model=MODEL_NAME,
        prompt=messages[-1]["content"],
        completion=full_output,
        usage={
            "input": o_data.get("prompt_eval_count", 0),
            "output": o_data.get("eval_count", 0),
            "total": o_data.get("prompt_eval_count", 0) + o_data.get("eval_count", 0)
        },
        metadata={"turn": step, "duration_ms": llm_ms}
    )

    print(f"[Turn {step}] Model Reasoning ({llm_ms:.1f}ms): {full_output[:100]}...")
    messages.append({"role": "assistant", "content": reply})

    if "WORKFLOW_COMPLETE:" in reply:
        print("\n>>> Real MCP Workflow Completed Successfully!")
        break

    match = re.search(r"```json\s*(.*?)\s*```", reply, re.DOTALL) or re.search(r"(\{.*\})", reply, re.DOTALL)
    if match:
        try:
            call = json.loads(match.group(1))
            action = call.get("action")
            if action == "search_tool":
                q = call.get("query", "")
                t_s = time.perf_counter()
                s_res = rpc_call("tools/call", {"name": "search_tool", "arguments": {"query": q, "limit": 2}})
                s_ms = (time.perf_counter() - t_s) * 1000
                hits = json.loads(s_res["result"]["content"][0]["text"])
                top_tool = hits[0]["id"] if hits else "none"
                print(f"  -> search_tool('{q}') -> Found '{top_tool}' in {s_ms:.3f} ms")

                trace.span("rust_search_graph", input_data={"query": q}, output_data={"hit": top_tool}, metadata={"ms": s_ms})
                messages.append({"role": "user", "content": f"Discovered tool schema: {json.dumps(hits[0] if hits else {})}. Please execute target tool."})

            elif action == "execute_tool":
                tid = call.get("tool_id", "")
                params = call.get("params", {})
                t_e = time.perf_counter()
                e_res = rpc_call("tools/call", {"name": "execute_tool", "arguments": {"tool_id": tid, "params": params}})
                e_ms = (time.perf_counter() - t_e) * 1000
                raw_text = e_res["result"]["content"][0]["text"]
                if raw_text.startswith("<untrusted_tool_output"):
                    raw_text = raw_text.split("\n", 1)[1].rsplit("\n</untrusted_tool_output>", 1)[0]
                res_content = json.loads(raw_text)
                success = res_content.get("success", False)
                print(f"  -> REAL MCP EXECUTION: '{tid}' -> Success: {success} ({e_ms:.2f} ms)")

                trace.span("real_mcp_stdio_dispatch", input_data={"tool_id": tid, "params": params}, output_data=res_content.get("data", {}), metadata={"ms": e_ms})
                messages.append({"role": "user", "content": f"Real MCP Result: {json.dumps(res_content.get('data', {}))[:300]}. Proceed to next step or output WORKFLOW_COMPLETE:"})

        except Exception as e:
            messages.append({"role": "user", "content": f"Tool execution error: {e}"})
    else:
        messages.append({"role": "user", "content": "Please continue with next step."})

    step += 1

mcp_proc.terminate()
telemetry.flush()
print("\nEvaluation completed and traces streamed to Langfuse!")
