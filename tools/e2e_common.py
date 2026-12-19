#!/usr/bin/env python3
"""
Comprehensive Real-World End-to-End Test Suite for mcp-infundo:
1. Scenario 1: Real Third-Party MCP Server Aggregation (@modelcontextprotocol/server-filesystem via Claude Code & Ollama)
2. Scenario 2: Zero-Trust Security & Policy Defense (Risk rejection, secret redaction sk-/AKIA, prompt-injection isolation)
3. Scenario 3: Live Rug-Pull / Schema Poisoning Quarantine (detecting parameter injection & preserving pinned schema)
4. Scenario 4: Fault Injection, Timeout Eviction & Circuit Breaker (hung worker SIGKILL & circuit isolation)
5. Scenario 5: Context Budget Truncation on Massive Payloads (500 KB object/array context protection)
6. Scenario 6: Official MCP Inspector Conformance (@modelcontextprotocol/inspector --cli)

Records metrics to benches/results/comprehensive_e2e_metrics.json and updates docs/reports/COMPREHENSIVE_E2E_REPORT.md.
"""
import os
import sys
import json
import time
import shutil
import subprocess
import signal
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET_BIN = ROOT / "target" / "release" / "mcp-infundo"
RESULTS_FILE = ROOT / "benches" / "results" / "comprehensive_e2e_metrics.json"
REPORT_FILE = ROOT / "docs" / "reports" / "COMPREHENSIVE_E2E_REPORT.md"
SCRATCH_DIR = ROOT / "target" / "tmp_e2e_test"
SCRATCH_DIR.mkdir(parents=True, exist_ok=True)

metrics_record = {
    "timestamp": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
    "environment": {
        "os": "linux",
        "binary": str(TARGET_BIN),
        "ollama_model": "gemma4:e4b",
        "claude_code_version": "2.1.226",
    },
    "scenarios": {}
}

def log(msg):
    print(f"\n[E2E-TEST] {msg}", flush=True)

# Helper for stdio JSON-RPC
class FunnelClient:
    def __init__(self, env_vars=None):
        env = os.environ.copy()
        if env_vars:
            env.update(env_vars)
        self.proc = subprocess.Popen(
            [str(TARGET_BIN)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            bufsize=1,
            env=env
        )
        self._req_id = 1
        # Initialize
        self.call("initialize", {"protocolVersion": "2024-11-05"})

    def call(self, method, params):
        req = {
            "jsonrpc": "2.0",
            "id": self._req_id,
            "method": method,
            "params": params
        }
        self._req_id += 1
        self.proc.stdin.write(json.dumps(req) + "\n")
        self.proc.stdin.flush()
        line = self.proc.stdout.readline()
        if not line:
            stderr = self.proc.stderr.read()
            raise RuntimeError(f"Server closed connection unexpectedly. Stderr: {stderr}")
        return json.loads(line)

    def close(self):
        try:
            self.proc.stdin.close()
            self.proc.terminate()
            self.proc.wait(timeout=2)
        except Exception:
            self.proc.kill()


# ==============================================================================
# Scenario 1: Real Third-Party MCP Server Aggregation
# ==============================================================================
