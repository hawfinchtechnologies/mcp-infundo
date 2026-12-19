#!/usr/bin/env python3
"""
Skeptical Gaps Benchmark Suite (G1, G2, G3, G4)
Produces machine-readable evidence at benches/results/skeptical_gaps_metrics.json:
  1. G3: Search Miss Rate & Exact Tool-ID Recall@k (k=1,3,5,10) with 95% Wilson CIs on N=200 tasks
  2. G4: Persistent Backend Pool vs. Process-per-Call Latency & Zero-Leak Verification
  3. G1/G2: 5-Condition Baseline Comparison (B0, B1, B2, B3, P) + Stacked Latency Budget
"""
from suite_common import *  # noqa: F401,F403
from suite_llm import *  # noqa: F401,F403


def evaluate_g1_g2_baselines(proc, tools_100, tools_1000, cases):
    print("\n[G1/G2] Running 5-Condition Multi-Baseline Comparison (B0, B1, B2, B3, P)...")
    eval_tasks = [
        {"intent": f"List all files and directories in '{ROOT}'", "expected_tool": "filesystem_list_v1", "expected_domain": "filesystem", "params": {"path": ROOT}},
        {"intent": f"Read the first 10 lines of '{os.path.join(ROOT, 'Cargo.toml')}'", "expected_tool": "filesystem_read_v1", "expected_domain": "filesystem", "params": {"path": os.path.join(ROOT, "Cargo.toml"), "head": 10}},
    ]
    # Seeded sample stratified by variant (v1/v2/batch/stream/async) so no variant is over-represented
    # and a fixed stride can never alias with the 5-variant cycle.
    import random

    rng = random.Random(42)
    by_variant = {}
    for tc in cases:
        by_variant.setdefault(tc["expected_tool"].rsplit("_", 1)[-1], []).append(tc)
    per_variant = max(1, BENCH_TASKS // len(by_variant))
    picked = []
    for variant in sorted(by_variant):
        picked.append(rng.sample(by_variant[variant], per_variant))
    for group in zip(*picked):  # interleave variants
        for tc in group:
            eval_tasks.append({
                "intent": tc["intent"],
                "expected_tool": tc["expected_tool"],
                "expected_domain": tc["expected_tool"].split("_")[0],
                "params": tc["params"],
            })

    model = BENCH_MODEL
    known_ids = {t["id"] for t in tools_1000}
    categories = sorted(list({t["path"][0] for t in tools_1000 if t.get("path")}))

    results = {}
    all_conds = ("B0_all_in_context", "B1_top5_pre_retrieved", "B2_client_search", "B3_category_menu", "P_edge_mcp_proxy")
    for cond in all_conds:
        if BENCH_CONDS and not any(cond.startswith(c) for c in BENCH_CONDS):
            continue
        per_task = []
        no_query_tasks = 0
        search_hits = 0
        fallbacks_before = THINKING_FALLBACKS["n"]
        tot_tokens = []
        latencies = []
        exact_matches = 0
        capability_matches = 0
        domain_matches = 0
        turns_list = []
        budget_llm = []
        budget_search = []
        budget_exec = []

        for idx, task in enumerate(eval_tasks):
            if idx and idx % 10 == 0:
                print(f"    [{cond}] {idx}/{len(eval_tasks)} tasks", flush=True)
            if cond == "B0_all_in_context":
                # Dump 100 full schemas (incl. the target) in prompt (1 turn)
                b0_blob = build_b0_context(tools_1000, task["expected_tool"])
                msgs = [
                    {"role": "system", "content": f"Available tools:\n{b0_blob}\nOutput JSON: {{\"tool_id\": \"...\", \"params\": {{...}}}}"},
                    {"role": "user", "content": task["intent"]},
                ]
                reply, itok, otok, l_ms = call_ollama(model, msgs)
                tot_tokens.append(itok + otok)
                latencies.append(l_ms)
                turns_list.append(1)
                budget_llm.append(l_ms)
                budget_search.append(0.0)
                budget_exec.append(0.0)
                ex, cap, dom = score(extract_chosen_tool(reply, known_ids), task)
                exact_matches += ex
                capability_matches += cap
                per_task.append({"i": idx, "expected": task["expected_tool"], "exact": bool(ex), "capability": bool(cap)})
                domain_matches += dom

            elif cond == "B1_top5_pre_retrieved":
                # Pre-retrieve top 5 schemas, inject into prompt (1 turn)
                ts = time.perf_counter()
                s_res = rpc(proc, 3000 + idx, "tools/call", {"name": "search_tool", "arguments": {"query": task["intent"], "limit": 5}})
                s_ms = (time.perf_counter() - ts) * 1000.0
                hits_text = s_res["result"]["content"][0]["text"]
                msgs = [
                    {"role": "system", "content": f"Top-5 candidate tools:\n{hits_text}\nOutput JSON: {{\"tool_id\": \"...\", \"params\": {{...}}}}"},
                    {"role": "user", "content": task["intent"]},
                ]
                reply, itok, otok, l_ms = call_ollama(model, msgs)
                tot_tokens.append(itok + otok)
                latencies.append(l_ms + s_ms)
                turns_list.append(1)
                budget_llm.append(l_ms)
                budget_search.append(s_ms)
                budget_exec.append(0.0)
                ex, cap, dom = score(extract_chosen_tool(reply, known_ids), task)
                exact_matches += ex
                capability_matches += cap
                per_task.append({"i": idx, "expected": task["expected_tool"], "exact": bool(ex), "capability": bool(cap)})
                domain_matches += dom

            elif cond == "B2_client_search":
                # Client-side unminified search: the MODEL writes the query (turn 1), then sees full schemas (turn 2)
                msgs1, r1, i1, o1, l1, query = model_search_query(model, "client_search", task["intent"])
                if query is None:
                    no_query_tasks += 1
                    tot_tokens.append(i1 + o1)
                    latencies.append(l1)
                    turns_list.append(1)
                    budget_llm.append(l1)
                    budget_search.append(0.0)
                    budget_exec.append(0.0)
                    per_task.append({"i": idx, "expected": task["expected_tool"], "exact": False, "capability": False, "no_query": True})
                    continue
                ts = time.perf_counter()
                s_res = rpc(proc, 4000 + idx, "tools/call", {"name": "search_tool", "arguments": {"query": query, "limit": 5}})
                s_ms = (time.perf_counter() - ts) * 1000.0
                hits = json.loads(s_res["result"]["content"][0]["text"])
                search_hits += any(capability_of(h["id"]) == capability_of(task["expected_tool"]) for h in hits)
                # Unminified schemas (simulating client search without schema pruning)
                by_id = {t["id"]: t for t in tools_1000}
                raw_hits = [by_id[h["id"]] for h in hits if h["id"] in by_id]  # search-rank order
                msgs2 = msgs1 + [
                    {"role": "assistant", "content": r1},
                    {"role": "user", "content": f"Search results:\n{json.dumps(raw_hits)}\nNow emit JSON with tool_id and params."},
                ]
                r2, i2, o2, l2 = call_ollama(model, msgs2)
                tot_tokens.append(i1 + o1 + i2 + o2)
                latencies.append(l1 + l2 + s_ms)
                turns_list.append(2)
                budget_llm.append(l1 + l2)
                budget_search.append(s_ms)
                budget_exec.append(0.0)
                ex, cap, dom = score(extract_chosen_tool(r2, known_ids), task)
                exact_matches += ex
                capability_matches += cap
                per_task.append({"i": idx, "expected": task["expected_tool"], "exact": bool(ex), "capability": bool(cap), "query": query})
                domain_matches += dom

            elif cond == "B3_category_menu":
                # Turn 1: Pick category from menu; Turn 2: Pick tool from category
                msgs1 = [
                    {"role": "system", "content": f"Pick one category from {categories}. Output JSON: {{\"category\": \"...\"}}"},
                    {"role": "user", "content": task["intent"]},
                ]
                r1, i1, o1, l1 = call_ollama(model, msgs1, num_predict=200)
                chosen_cat = parse_category(r1, categories)  # strict; None if the model named none
                cat_tools = [{"id": t["id"], "summary": t["summary"]} for t in tools_1000 if t.get("path") and t["path"][0] == chosen_cat] if chosen_cat else []
                msgs2 = msgs1 + [
                    {"role": "assistant", "content": r1},
                    {"role": "user", "content": f"Tools in category '{chosen_cat}':\n{json.dumps(cat_tools)}\nPick exact tool_id and params."},
                ]
                r2, i2, o2, l2 = call_ollama(model, msgs2)
                tot_tokens.append(i1 + o1 + i2 + o2)
                latencies.append(l1 + l2)
                turns_list.append(2)
                budget_llm.append(l1 + l2)
                budget_search.append(0.0)
                budget_exec.append(0.0)
                ex, cap, dom = score(extract_chosen_tool(r2, known_ids), task)
                exact_matches += ex
                capability_matches += cap
                per_task.append({"i": idx, "expected": task["expected_tool"], "exact": bool(ex), "capability": bool(cap)})
                domain_matches += dom

            elif cond == "P_edge_mcp_proxy":
                # Turn 1: the MODEL writes the search_tool query; turn 2: execute_tool via compact schema + policy + pooled backend
                msgs1, r1, i1, o1, l1, query = model_search_query(model, "search_tool", task["intent"])
                if query is None:
                    no_query_tasks += 1
                    tot_tokens.append(i1 + o1)
                    latencies.append(l1)
                    turns_list.append(1)
                    budget_llm.append(l1)
                    budget_search.append(0.0)
                    budget_exec.append(0.0)
                    per_task.append({"i": idx, "expected": task["expected_tool"], "exact": False, "capability": False, "no_query": True})
                    continue
                ts = time.perf_counter()
                s_res = rpc(proc, 5000 + idx, "tools/call", {"name": "search_tool", "arguments": {"query": query, "limit": 5}})
                s_ms = (time.perf_counter() - ts) * 1000.0
                hits_text = s_res["result"]["content"][0]["text"]
                hits = json.loads(hits_text)
                search_hits += any(capability_of(h["id"]) == capability_of(task["expected_tool"]) for h in hits)
                msgs2 = msgs1 + [
                    {"role": "assistant", "content": r1},
                    {"role": "user", "content": f"search_tool hits (compact schema):\n{hits_text}\nEmit JSON calling execute_tool with tool_id and params."},
                ]
                r2, i2, o2, l2 = call_ollama(model, msgs2)
                chosen_id = extract_chosen_tool(r2, known_ids)
                e_ms = 0.0
                if chosen_id:
                    te = time.perf_counter()
                    rpc(proc, 6000 + idx, "tools/call", {"name": "execute_tool", "arguments": {"tool_id": chosen_id, "params": task["params"]}})
                    e_ms = (time.perf_counter() - te) * 1000.0

                tot_tokens.append(i1 + o1 + i2 + o2)
                latencies.append(l1 + l2 + s_ms + e_ms)
                turns_list.append(2)
                budget_llm.append(l1 + l2)
                budget_search.append(s_ms)
                budget_exec.append(e_ms)
                ex, cap, dom = score(chosen_id, task)
                exact_matches += ex
                capability_matches += cap
                per_task.append({"i": idx, "expected": task["expected_tool"], "exact": bool(ex), "capability": bool(cap), "query": query})
                domain_matches += dom

        n = len(eval_tasks)
        results[cond] = {
            "tasks_n": n,
            "model": model,
            "turns_per_task": round(statistics.mean(turns_list), 2),
            "total_tokens_per_task": {
                "mean": round(statistics.mean(tot_tokens), 1),
                "median_p50": percentile(tot_tokens, 50),
                "p95": percentile(tot_tokens, 95),
            },
            "end_to_end_latency_ms": {
                "mean": round(statistics.mean(latencies), 1),
                "median_p50": percentile(latencies, 50),
                "p95": percentile(latencies, 95),
            },
            "no_query_tasks": no_query_tasks,
            "model_query_search_hit_at5": search_hits,
            "per_task": per_task,
            "empty_content_llm_replies": THINKING_FALLBACKS["n"] - fallbacks_before,
            "capability_accuracy_pct": round((capability_matches / n) * 100, 1),
            "capability_accuracy_ci95": list(wilson_ci(int(capability_matches), n)),
            "exact_tool_accuracy_ci95": list(wilson_ci(int(exact_matches), n)),
            "exact_tool_accuracy_pct": round((exact_matches / n) * 100, 1),
            "domain_accuracy_pct": round((domain_matches / n) * 100, 1),
            "latency_budget_breakdown_ms": {
                "llm_inference_ms": round(statistics.mean(budget_llm), 2),
                "search_traversal_ms": round(statistics.mean(budget_search), 3),
                "policy_and_backend_exec_ms": round(statistics.mean(budget_exec), 2),
            },
        }
        print(
            f"  -> {cond}: Tokens/task={results[cond]['total_tokens_per_task']['mean']} | "
            f"Latency(p50)={results[cond]['end_to_end_latency_ms']['median_p50']}ms | "
            f"CapAcc={results[cond]['capability_accuracy_pct']}% | "
            f"ExactAcc={results[cond]['exact_tool_accuracy_pct']}% | "
            f"DomainAcc={results[cond]['domain_accuracy_pct']}%"
        )

    return results


def main():
    os.makedirs(os.path.dirname(OUT_JSON), exist_ok=True)
    with open(MANIFEST_1000) as f:
        tools_1000 = json.load(f)
    with open(MANIFEST_100) as f:
        tools_100 = json.load(f)
    with open(TEST_CASES_1000) as f:
        cases = json.load(f)

    proc = start_proxy(MANIFEST_1000)
    g3 = g4 = None
    try:
        if not BENCH_ONLY_G1:
            g3 = evaluate_g3_retrieval(proc, cases, sample_n=200)
            g4 = evaluate_g4_backend_pool(proc)
        g1_g2 = evaluate_g1_g2_baselines(proc, tools_100, tools_1000, cases)
    finally:
        proc.terminate()
        proc.wait(timeout=5)

    commit_hash = (
        subprocess.check_output(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT)
        .decode()
        .strip()
    )
    report = {}
    if BENCH_ONLY_G1 and os.path.exists(OUT_JSON):
        with open(OUT_JSON) as f:
            report = json.load(f)
    report.update({
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "git_commit": commit_hash,
    })
    if g3 is not None:
        report["g3_retrieval_and_miss_rate"] = g3
        report["g4_persistent_backend_pool"] = g4
    merged = dict(report.get("g1_g2_multi_baseline_comparison", {})) if (BENCH_ONLY_G1 and BENCH_CONDS) else {}
    merged.update(g1_g2)
    report["g1_g2_multi_baseline_comparison"] = merged
    report["g1_g2_run_config"] = {"model": BENCH_MODEL, "tasks": next(iter(g1_g2.values()))["tasks_n"], "conditions_in_this_run": list(g1_g2), "seed": 42, "temperature": 0.0, "think": BENCH_THINK}
    with open(OUT_JSON, "w") as f:
        json.dump(report, f, indent=2)
    print(f"\nSaved complete skeptical-gaps metrics to {OUT_JSON}")


if __name__ == "__main__":
    main()
