# Observability & Real-Time Telemetry Report (Langfuse / OpenTelemetry)

## 1. Observability Architecture

To provide enterprise-grade observability and benchmark statistics, we implemented an OpenTelemetry/Langfuse-compliant telemetry system in [tools/telemetry.py](../../tools/telemetry.py) and instrumented the evaluation workflow in `examples/eval_with_telemetry.py`.

```
┌────────────────────────────────────────────────────────┐
│                   LOCAL AGENT / MODEL                  │
│                     (gemma4:12b)                       │
└──────────────────────────┬─────────────────────────────┘
                           │
                 Prompt & Tool Invocations
                           │
                           ▼
┌────────────────────────────────────────────────────────┐
│         OPEN-TELEMETRY & LANGFUSE TELEMETRY            │
│  - Captures Root Traces (trace-create)                 │
│  - Captures LLM Reasoning & Tokens (generation-create) │
│  - Captures Rust Search & Dispatch (span-create)       │
└──────────────────────────┬─────────────────────────────┘
                           │
            Dual Exporter Mode (Local + Remote)
                           │
       ┌───────────────────┴───────────────────┐
       ▼                                       ▼
┌───────────────────────────────┐ ┌──────────────────────────────┐
│  LOCAL STRUCTURED EXPORTER    │ │   REMOTE LANGFUSE INGESTION  │
│  benches/results/langfuse_traces.json│ │   (Cloud or Self-Hosted)     │
│  (Zero-config, immediately    │ │   Active when keys provided: │
│   inspectable)                │ │   LANGFUSE_PUBLIC_KEY        │
│                               │ │   LANGFUSE_SECRET_KEY        │
└───────────────────────────────┘ └──────────────────────────────┘
```

---

## 2. Telemetry Schema & Event Ingestion

The telemetry engine conforms directly to the **Langfuse Ingestion API v2**:

1. **`trace-create` (Root Session Context):**
   * Captures the high-level workflow ID, timestamp, edge device identifier (`userId`), and system architecture metadata (`total_tools_in_graph: 1000`, `rust_mcp_proxy`).
2. **`generation-create` (LLM Observability):**
   * Records model ID (`gemma4:12b`), execution duration per turn (~5.4s), and exact token counts (`prompt_eval_count`, `eval_count`).
3. **`span-create` (Rust Traversal & Dispatch Telemetry):**
   * Records high-precision execution timings of `search_tool` (sub-millisecond ~0.15ms) and `execute_tool` (policy validation, schema verification, and dispatch).

---

## 3. Sample Captured Trace Event

From [benches/results/langfuse_traces.json](../../benches/results/langfuse_traces.json):

```json
{
  "id": "e8ba5d23-281b-4cf7-9a02-53b75494a82a",
  "type": "generation-create",
  "timestamp": "2026-11-03T03:05:07Z",
  "body": {
    "id": "893c5d64-e4c3-4d4c-a61e-8fe536a0fb4e",
    "traceId": "trace_e2e_1793675086",
    "name": "turn_1_llm_reasoning",
    "model": "gemma4:12b",
    "usage": {
      "input": 142,
      "output": 128,
      "total": 270
    },
    "metadata": {
      "duration_ms": 5527.8,
      "turn": 1
    }
  }
}
```

---

## 4. How to Connect Your Remote Langfuse Dashboard

Whenever you wish to push telemetry events in real time to a live Langfuse UI:

```bash
export LANGFUSE_PUBLIC_KEY="pk-lf-..."
export LANGFUSE_SECRET_KEY="sk-lf-..."
export LANGFUSE_HOST="https://cloud.langfuse.com" # or your self-hosted URL

python3 benchmarks/eval_real_mcp.py
```

The telemetry engine automatically checks for these environment variables and batches all spans directly to your Langfuse dashboard over HTTPS while continuing to write the local audit trail.
