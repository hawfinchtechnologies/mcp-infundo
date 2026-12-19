#!/usr/bin/env python3
"""Quick (minutes, not hours) diagnostic: is the weak first turn of the 2-call benchmark conditions a
problem with OUR prompt/harness or with the MODEL?

For a handful of tasks it asks each model to write a search query under 4 prompt styles and checks
(1) did the model produce a usable query at all, and (2) does that query retrieve the right
capability from the real proxy (recall@5), versus searching with the raw task intent.

Usage: python3 tools/diagnose_turn1.py [model ...]   (default: gemma4:e4b gemma4:12b)
Requires: Ollama running, target/release/mcp-server built, `source tools/bench_env.sh`.
"""
import json
import os
import random
import re
import sys
import time
import urllib.request

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
sys.path.insert(0, os.path.join(ROOT, "benchmarks"))
import suite_skeptical_gaps as suite  # noqa: E402  (reuses start_proxy / rpc / capability_of)

N_TASKS = 8
SEARCH_TOOL = {
    "type": "function",
    "function": {
        "name": "search_tool",
        "description": "Search the tool registry. Always call this first to discover tools.",
        "parameters": {"type": "object", "properties": {"query": {"type": "string", "description": "short keywords for the capability needed"}}, "required": ["query"]},
    },
}
EXECUTE_TOOL = {
    "type": "function",
    "function": {
        "name": "execute_tool",
        "description": "Execute a tool found via search_tool.",
        "parameters": {"type": "object", "properties": {"tool_id": {"type": "string"}, "params": {"type": "object"}}, "required": ["tool_id", "params"]},
    },
}

STRICT = (
    "You are a tool-routing agent. Never answer the user's request yourself. "
    'Reply with ONLY a JSON object and no other text: {"tool": "search_tool", "query": "<2-5 keywords>"}'
)
FEWSHOT = STRICT + '\nExample:\nUser: perform upload on cloud_aws\nAssistant: {"tool": "search_tool", "query": "s3 upload cloud"}'

STYLES = {
    "current_prompt": "You have 2 meta-tools: search_tool(query) and execute_tool(tool_id, params). Call search_tool first.",
    "strict_json": STRICT,
    "strict_json_fewshot": FEWSHOT,
    "native_tool_calling": None,  # uses Ollama's `tools` parameter
}


def chat(model, messages, tools=None, num_predict=80):
    body = {"model": model, "messages": messages, "stream": False, "think": False,
            "options": {"temperature": 0.0, "seed": 42, "num_predict": num_predict}}
    if tools:
        body["tools"] = tools
    req = urllib.request.Request(suite.OLLAMA_CHAT_URL, data=json.dumps(body).encode(), headers={"Content-Type": "application/json"})
    t0 = time.perf_counter()
    with urllib.request.urlopen(req, timeout=180) as resp:
        data = json.loads(resp.read().decode())
    return data["message"], (time.perf_counter() - t0) * 1000.0, data.get("eval_count", 0)


def extract_query(style, message):
    """The query the model asked to search for, or None if it did not make a search call."""
    if style == "native_tool_calling":
        for call in message.get("tool_calls") or []:
            fn = call.get("function", {})
            q = (fn.get("arguments") or {}).get("query")
            if fn.get("name") == "search_tool" and isinstance(q, str) and q.strip():
                return q.strip()
        return None
    text = message.get("content") or ""
    for m in re.finditer(r"\{[^{}]*\}", text):
        try:
            obj = json.loads(m.group(0))
        except ValueError:
            continue
        q = obj.get("query") if isinstance(obj, dict) else None
        if isinstance(q, str) and q.strip():
            return q.strip()
    return None


def recall_at_5(proc, query, expected_tool, req_id):
    res = suite.rpc(proc, req_id, "tools/call", {"name": "search_tool", "arguments": {"query": query, "limit": 5}})
    hits = json.loads(res["result"]["content"][0]["text"])
    cap = suite.capability_of(expected_tool)
    return any(suite.capability_of(h["id"]) == cap for h in hits)


def main(models):
    cases = json.load(open(suite.TEST_CASES_1000))
    tasks = random.Random(7).sample(cases, N_TASKS)
    proc = suite.start_proxy(suite.MANIFEST_1000)
    try:
        base = sum(recall_at_5(proc, t["intent"], t["expected_tool"], 100 + i) for i, t in enumerate(tasks))
        print(f"Baseline (search with the raw task text): recall@5 = {base}/{N_TASKS}\n")
        for model in models:
            print(f"=== {model} ===")
            print(f"{'prompt style':24}{'made a query':>14}{'recall@5 of its query':>24}{'avg ms':>9}{'avg tokens':>12}")
            for style, system in STYLES.items():
                made = found = 0
                ms_total = tok_total = 0
                for i, t in enumerate(tasks):
                    msgs = [{"role": "user", "content": t["intent"]}]
                    if system:
                        msgs.insert(0, {"role": "system", "content": system})
                    tools = [SEARCH_TOOL, EXECUTE_TOOL] if style == "native_tool_calling" else None
                    msg, ms, toks = chat(model, msgs, tools)
                    ms_total += ms
                    tok_total += toks
                    q = extract_query(style, msg)
                    if q:
                        made += 1
                        found += recall_at_5(proc, q, t["expected_tool"], 1000 + i)
                print(f"{style:24}{made:>8}/{N_TASKS:<5}{found:>18}/{N_TASKS:<5}{ms_total / N_TASKS:>9.0f}{tok_total / N_TASKS:>12.0f}")
            print()
    finally:
        proc.terminate()


if __name__ == "__main__":
    main(sys.argv[1:] or ["gemma4:e4b", "gemma4:12b"])
