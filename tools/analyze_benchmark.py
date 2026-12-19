#!/usr/bin/env python3
"""Summarize a skeptical-gaps metrics JSON: accuracy with Wilson CIs, empty-reply counts and
exact two-sided McNemar tests of the proxy (P) against every other condition (paired per task)."""
import json
import sys
from math import comb


def mcnemar_exact(b, c):
    """Two-sided exact McNemar p-value from discordant counts (b: A-only correct, c: B-only correct)."""
    n = b + c
    if n == 0:
        return 1.0
    k = min(b, c)
    return min(1.0, 2 * sum(comb(n, i) for i in range(k + 1)) / 2**n)


def main(path):
    d = json.load(open(path))
    g = d["g1_g2_multi_baseline_comparison"]
    print(f"{path}  run_config={d.get('g1_g2_run_config')}")
    print(f"{'condition':24}{'N':>4}{'tok':>8}{'p50 ms':>9}{'cap %':>7}{'cap CI95':>16}{'exact %':>9}{'empty':>7}")
    for k, v in g.items():
        ci = v.get("capability_accuracy_ci95", ["?", "?"])
        print(f"{k:24}{v['tasks_n']:>4}{v['total_tokens_per_task']['mean']:>8}{v['end_to_end_latency_ms']['median_p50']:>9}"
              f"{v['capability_accuracy_pct']:>7}{str(ci):>16}{v['exact_tool_accuracy_pct']:>9}{v.get('empty_content_llm_replies', 'n/a'):>7}")
    p = g.get("P_edge_mcp_proxy", {}).get("per_task")
    if not p:
        return
    print("\nPaired exact McNemar, proxy (P) vs other  [P-only correct / other-only correct / p-value]")
    for metric in ("capability", "exact"):
        for k, v in g.items():
            if k.startswith("P_") or not v.get("per_task"):
                continue
            o = {t["i"]: t[metric] for t in v["per_task"]}
            b = sum(1 for t in p if t[metric] and not o[t["i"]])
            c = sum(1 for t in p if not t[metric] and o[t["i"]])
            print(f"  {metric:10} P vs {k:22} {b:>3} / {c:<3}  p={mcnemar_exact(b, c):.4f}")


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else "benches/results/skeptical_gaps_metrics.json")
