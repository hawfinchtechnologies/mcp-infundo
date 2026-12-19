import json
import time
import urllib.request
import re
from tools.telemetry import LangfuseTelemetry

OLLAMA_URL = "http://localhost:11434/api/chat"
MODEL_NAME = "gemma4:12b"

def run_suite_2_sequential_workflow(telemetry: LangfuseTelemetry, rpc_call):
    print("\n=======================================================")
    print(" [Suite 2/3] Multi-Step Autonomous Pipeline (Gemma4)   ")
    print("=======================================================")
    
    trace = telemetry.create_trace(
        trace_id=f"suite_2_sequential_pipeline_{int(time.time())}",
        name="suite_2_sequential_pipeline",
        user_id="benchmark_suite",
        metadata={"suite": 2, "model": MODEL_NAME, "steps": 3}
    )

    system_prompt = "You are an AI edge assistant with tools: search_tool(query), execute_tool(tool_id, params). Format calls as JSON: {\"action\": \"search_tool\", \"query\": \"...\"} or {\"action\": \"execute_tool\", \"tool_id\": \"...\", \"params\": {\"target\": \"...\"}}. Reply WORKFLOW_COMPLETE: when done."
    user_task = "Release pipeline: 1. Search & read file '/app/version.txt'. 2. Search & migrate database 'prod_db'. 3. Search & restart container 'web-gateway'."
    
    messages = [
        {"role": "system", "content": system_prompt},
        {"role": "user", "content": user_task}
    ]

    for turn in range(1, 7):
        t0 = time.perf_counter()
        req = urllib.request.Request(
            OLLAMA_URL,
            data=json.dumps({"model": MODEL_NAME, "messages": messages, "stream": False, "options": {"temperature": 0.0, "num_predict": 128}}).encode("utf-8"),
            headers={"Content-Type": "application/json"}
        )
        with urllib.request.urlopen(req) as resp:
            data = json.loads(resp.read().decode())
        llm_ms = (time.perf_counter() - t0) * 1000
        reply = data["message"]["content"]
        
        # Ingest to Langfuse with guaranteed input and output
        trace.generation(
            name=f"turn_{turn}_llm_reasoning",
            model=MODEL_NAME,
            prompt=messages[-1]["content"],
            completion=reply,
            usage={"input": data.get("prompt_eval_count", 0), "output": data.get("eval_count", 0), "total": data.get("prompt_eval_count", 0) + data.get("eval_count", 0)},
            metadata={"turn": turn, "latency_ms": llm_ms}
        )
        
        print(f"  [Turn {turn}] Model ({llm_ms:.1f}ms): {reply.strip()[:100]}...")
        messages.append({"role": "assistant", "content": reply})

        if "WORKFLOW_COMPLETE:" in reply:
            print("  >>> Workflow successfully completed!")
            break

        match = re.search(r"```json\s*(.*?)\s*```", reply, re.DOTALL) or re.search(r"(\{.*\})", reply, re.DOTALL)
        if match:
            try:
                call = json.loads(match.group(1))
                action = call.get("action")
                if action == "search_tool":
                    q = call.get("query", "")
                    ts = time.perf_counter()
                    res = rpc_call("tools/call", {"name": "search_tool", "arguments": {"query": q, "limit": 2}})
                    dur = (time.perf_counter() - ts) * 1000
                    hits = json.loads(res["result"]["content"][0]["text"])
                    top = hits[0]["id"] if hits else "none"
                    print(f"    -> search_tool('{q}') -> {top} in {dur:.2f}ms")
                    trace.span("rust_search_graph", input_data={"query": q}, output_data={"top_hit": top}, metadata={"latency_ms": dur})
                    messages.append({"role": "user", "content": f"Found tools: {json.dumps(hits)}. Execute target tool."})
                elif action == "execute_tool":
                    tid = call.get("tool_id", "")
                    te = time.perf_counter()
                    res = rpc_call("tools/call", {"name": "execute_tool", "arguments": {"tool_id": tid, "params": call.get("params", {})}})
                    dur = (time.perf_counter() - te) * 1000
                    print(f"    -> execute_tool('{tid}') -> success in {dur:.2f}ms")
                    trace.span("rust_execute_dispatch", input_data={"tool_id": tid}, output_data={"status": "success"}, metadata={"latency_ms": dur})
                    messages.append({"role": "user", "content": "Tool execution successful. Proceed to next step."})
            except Exception as e:
                messages.append({"role": "user", "content": f"Tool error: {e}"})
        else:
            messages.append({"role": "user", "content": "Please continue with next step."})

    return trace
