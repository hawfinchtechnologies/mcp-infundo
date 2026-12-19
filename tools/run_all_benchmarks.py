#!/usr/bin/env python3
"""
Master Benchmark Runner for Rust Edge MCP Proxy.
Executes all evaluation suites and streams real-time telemetry to Langfuse.
"""

import os
import sys
import json
import subprocess
import time

# Ensure imports resolve
sys.path.insert(0, os.path.abspath("."))

from tools.telemetry import LangfuseTelemetry
from benchmarks.suite_context import run_suite_1_context_comparison
from benchmarks.suite_sequential import run_suite_2_sequential_workflow
from benchmarks.suite_scale import run_suite_3_scale_1000

MCP_BIN = "./target/release/mcp-server"

def start_mcp_server():
    if not os.path.exists(MCP_BIN):
        print(f"Building release server: {MCP_BIN}...")
        subprocess.run(["cargo", "build", "--release"], check=True)

    proc = subprocess.Popen(
        [MCP_BIN],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        text=True,
        bufsize=1
    )
    return proc

def make_rpc_caller(proc):
    def rpc_call(method, params):
        req = {"jsonrpc": "2.0", "id": 1, "method": method, "params": params}
        proc.stdin.write(json.dumps(req) + "\n")
        proc.stdin.flush()
        line = proc.stdout.readline()
        return json.loads(line)
    return rpc_call

def main():
    print("=================================================================")
    print("         EDGE MCP PROXY - MASTER BENCHMARK RUNNER                ")
    print("=================================================================")

    telemetry = LangfuseTelemetry(
        host=os.environ.get("LANGFUSE_HOST", "http://localhost:3001"),
        public_key=os.environ.get("LANGFUSE_PUBLIC_KEY", ""),
        secret_key=os.environ.get("LANGFUSE_SECRET_KEY", ""),
        local_path="benches/results/master_benchmark_traces.json"
    )

    print(f"Target Telemetry Dashboard: {telemetry.host}")

    mcp_proc = start_mcp_server()
    rpc_call = make_rpc_caller(mcp_proc)
    rpc_call("initialize", {})

    t_suite_start = time.perf_counter()

    try:
        # Suite 1: Upfront Token & Context Comparison
        run_suite_1_context_comparison(telemetry)

        # Suite 2: Multi-Step Sequential Autonomous Pipeline
        run_suite_2_sequential_workflow(telemetry, rpc_call)

        # Suite 3: 1,000-Tool Scale Benchmark with Live Ollama Invocations
        run_suite_3_scale_1000(telemetry, rpc_call)

    finally:
        mcp_proc.terminate()
        telemetry.flush()

    total_time = time.perf_counter() - t_suite_start
    print("\n=================================================================")
    print(f"  ALL BENCHMARK SUITES COMPLETED IN {total_time:.2f} SECONDS")
    print("  View full live traces & charts at: http://localhost:3001")
    print("=================================================================")

if __name__ == "__main__":
    main()
