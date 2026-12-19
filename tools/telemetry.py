import os
import json
import time
import uuid
import urllib.request

class LangfuseTelemetry:
    """
    OpenTelemetry & Langfuse v2 compliant client.
    Guarantees 'input' and 'output' payloads are populated for full UI visibility.
    """
    def __init__(self, host=None, public_key=None, secret_key=None, local_path="benches/results/langfuse_traces.json"):
        self.host = (host or os.environ.get("LANGFUSE_HOST", "http://localhost:3001")).rstrip("/")
        self.public_key = public_key or os.environ.get("LANGFUSE_PUBLIC_KEY", "")
        self.secret_key = secret_key or os.environ.get("LANGFUSE_SECRET_KEY", "")
        self.local_path = local_path
        self.events = []
        self.has_credentials = bool(self.public_key and self.secret_key)

    def create_trace(self, trace_id, name, user_id=None, metadata=None):
        return TraceContext(self, trace_id, name, user_id, metadata)

    def record_event(self, event_type, body):
        self.events.append({
            "id": str(uuid.uuid4()),
            "type": event_type,
            "timestamp": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
            "body": body
        })

    def flush(self):
        # 1. Local backup
        os.makedirs(os.path.dirname(self.local_path), exist_ok=True)
        with open(self.local_path, "w") as f:
            json.dump({
                "exporter": "langfuse_v2",
                "events_count": len(self.events),
                "events": self.events
            }, f, indent=2)

        # 2. Push to Langfuse
        if self.has_credentials and self.events:
            url = f"{self.host}/api/public/ingestion"
            import base64
            auth_str = f"{self.public_key}:{self.secret_key}"
            auth_b64 = base64.b64encode(auth_str.encode("utf-8")).decode("utf-8")
            
            payload = {"batch": self.events}
            req = urllib.request.Request(
                url,
                data=json.dumps(payload).encode("utf-8"),
                headers={
                    "Content-Type": "application/json",
                    "Authorization": f"Basic {auth_b64}"
                }
            )
            try:
                with urllib.request.urlopen(req, timeout=15) as resp:
                    print(f"  [Telemetry] Ingested {len(self.events)} events to Langfuse ({resp.status})")
            except Exception as e:
                print(f"  [Telemetry] Push failed: {e}")

class TraceContext:
    def __init__(self, client, trace_id, name, user_id=None, metadata=None):
        self.client = client
        self.trace_id = trace_id
        self.name = name
        self.user_id = user_id or "edge_benchmark_runner"
        self.metadata = metadata or {}
        
        self.client.record_event("trace-create", {
            "id": self.trace_id,
            "name": self.name,
            "userId": self.user_id,
            "metadata": self.metadata
        })

    def span(self, name, input_data=None, output_data=None, start_time=None, end_time=None, metadata=None):
        span_id = str(uuid.uuid4())
        self.client.record_event("span-create", {
            "id": span_id,
            "traceId": self.trace_id,
            "name": name,
            "startTime": start_time or time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
            "endTime": end_time or time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
            "input": input_data,
            "output": output_data,
            "metadata": metadata or {}
        })
        return span_id

    def generation(self, name, model, prompt, completion, usage=None, metadata=None):
        gen_id = str(uuid.uuid4())
        self.client.record_event("generation-create", {
            "id": gen_id,
            "traceId": self.trace_id,
            "name": name,
            "model": model,
            "input": prompt,
            "output": completion,
            "prompt": prompt,
            "completion": completion,
            "usage": usage or {},
            "metadata": metadata or {}
        })
        return gen_id
