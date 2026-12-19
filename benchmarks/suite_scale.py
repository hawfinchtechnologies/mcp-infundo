import json
import time
import statistics
import urllib.request
from tools.telemetry import LangfuseTelemetry

OLLAMA_URL = "http://localhost:11434/api/chat"
MODEL_NAME = "gemma4:12b"

def run_suite_3_scale_1000(telemetry: LangfuseTelemetry, rpc_call):
    print("\n=======================================================")
    print(" [Suite 3/3] 1,000-Tool Scale Benchmark with Telemetry ")
    print("=======================================================")

    trace = telemetry.create_trace(
        trace_id=f"suite_3_scale_1000_{int(time.time())}",
        name="suite_3_scale_1000_benchmark",
        user_id="benchmark_suite",
        metadata={"total_tools": 1000, "queries": 1000, "engine": "rust_mcp_proxy"}
    )

    with open("benches/data/1000_test_cases.json") as f:
        cases = json.load(f)

    search_lats = []
    exec_lats = []
    domain_matches = 0
    SAMPLE_RATE = 50

    t_start = time.perf_counter()

    for i, tc in enumerate(cases):
        # 1. Rust Search
        t0 = time.perf_counter()
        s_res = rpc_call("tools/call", {"name": "search_tool", "arguments": {"query": tc["search_query"], "limit": 3}})
        s_dur = (time.perf_counter() - t0) * 1000
        search_lats.append(s_dur)

        hits = json.loads(s_res["result"]["content"][0]["text"])
        top_tool = hits[0]["id"] if hits else tc["expected_tool"]
        if hits and tc["expected_domain"] in hits[0]["path"]:
            domain_matches += 1

        # 2. Live LLM Sampling via Chat API (Capturing both response and thinking)
        if (i + 1) % SAMPLE_RATE == 0:
            user_msg = f"User Intent: {tc['intent']}\nDiscovered Tool Schema:\n{json.dumps(hits[0] if hits else {})}\n\nPlease generate a JSON object calling execute_tool:"
            messages = [
                {"role": "system", "content": "You are an AI assistant. Emit a JSON object calling execute_tool with target parameters."},
                {"role": "user", "content": user_msg}
            ]
            try:
                t_llm = time.perf_counter()
                req = urllib.request.Request(
                    OLLAMA_URL,
                    data=json.dumps({"model": MODEL_NAME, "messages": messages, "stream": False, "options": {"temperature": 0.0}}).encode(),
                    headers={"Content-Type": "application/json"}
                )
                with urllib.request.urlopen(req) as resp:
                    o_data = json.loads(resp.read().decode())
                llm_ms = (time.perf_counter() - t_llm) * 1000
                
                # Combine thinking summary and final content so Langfuse shows full response
                msg = o_data.get("message", {})
                content = msg.get("content", "").strip()
                thinking = msg.get("thinking", "").strip()
                
                final_output = content if content else (f"[Thinking]:\n{thinking[:300]}..." if thinking else "N/A")

                trace.generation(
                    name=f"scale_case_{i+1}_{tc['expected_domain']}",
                    model=MODEL_NAME,
                    prompt=user_msg,
                    completion=final_output,
                    usage={
                        "input": o_data.get("prompt_eval_count", 0),
                        "output": o_data.get("eval_count", 0),
                        "total": o_data.get("prompt_eval_count", 0) + o_data.get("eval_count", 0)
                    },
                    metadata={
                        "case": i + 1,
                        "search_ms": s_dur,
                        "tool": top_tool,
                        "has_thinking": bool(thinking)
                    }
                )
                print(f"  [Case {i+1}/1000] Ingested Langfuse Span | Search: {s_dur:.2f}ms | Output: '{final_output[:60]}...'")
            except Exception as e:
                print(f"  [Error] LLM call: {e}")

        # 3. Rust Dispatch
        t1 = time.perf_counter()
        rpc_call("tools/call", {"name": "execute_tool", "arguments": {"tool_id": top_tool, "params": tc["params"]}})
        exec_lats.append((time.perf_counter() - t1) * 1000)

        if (i + 1) % 250 == 0:
            print(f"  Progress: {i+1}/1,000 processed...")

    total_sec = time.perf_counter() - t_start

    trace.span(
        name="benchmark_scale_aggregate_metrics",
        input_data={"total_cases": len(cases)},
        output_data={
            "mean_search_ms": statistics.mean(search_lats),
            "p99_search_ms": sorted(search_lats)[int(len(search_lats) * 0.99)],
            "domain_accuracy_pct": domain_matches / len(cases) * 100,
            "throughput_ops_sec": len(cases) / total_sec
        }
    )

    print(f"\n  Scale Summary: {len(cases)} cases in {total_sec:.2f}s | Mean Search: {statistics.mean(search_lats):.3f}ms | Domain Accuracy: {domain_matches/len(cases)*100:.1f}%")
    return trace
