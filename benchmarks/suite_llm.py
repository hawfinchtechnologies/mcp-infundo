"""LLM client calls and tool-selection scoring helpers for the skeptical-gaps suite."""
from suite_common import *  # noqa: F401,F403
from suite_common import _load_dotenv  # noqa: F401


THINKING_FALLBACKS = {"n": 0}  # replies whose visible content was empty (scored from reasoning text)


def call_openrouter(model: str, messages: list, num_predict: int = 160):
    api_key = os.environ.get("OPENROUTER_API_KEY", "").strip()
    if not api_key or api_key == "sk-or-v1-your-key-here":
        raise RuntimeError(
            "OPENROUTER_API_KEY is missing or still set to the placeholder in .env. "
            "Please paste your real OpenRouter key into .env."
        )
    payload = {
        "model": model,
        "messages": messages,
        "temperature": 0.0,
        "seed": 42,
        "max_tokens": num_predict,
    }
    headers = {
        "Content-Type": "application/json",
        "Authorization": f"Bearer {api_key}",
        "HTTP-Referer": "https://github.com/hawfinchtechnologies/mcp-infundo",
        "X-Title": "mcp-infundo-benchmark",
    }
    for attempt in range(4):
        t0 = time.perf_counter()
        req = urllib.request.Request(
            OPENROUTER_CHAT_URL,
            data=json.dumps(payload).encode("utf-8"),
            headers=headers,
        )
        try:
            with urllib.request.urlopen(req, timeout=90) as resp:
                data = json.loads(resp.read().decode("utf-8"))
            ms = (time.perf_counter() - t0) * 1000.0
            choice = (data.get("choices") or [{}])[0]
            msg = choice.get("message") or {}
            content = (msg.get("content") or "").strip()
            if not content:
                THINKING_FALLBACKS["n"] += 1
                content = (msg.get("reasoning") or "").strip()
            usage = data.get("usage") or {}
            in_tok = usage.get("prompt_tokens", 0)
            out_tok = usage.get("completion_tokens", 0)
            return content, in_tok, out_tok, ms
        except urllib.error.HTTPError as e:
            if e.code in (429, 500, 502, 503, 504) and attempt < 3:
                time.sleep(1.5 * (2 ** attempt))
                continue
            body = e.read().decode("utf-8", errors="replace")
            raise RuntimeError(f"OpenRouter HTTP {e.code}: {body}") from e


def call_ollama(model: str, messages: list, num_predict: int = 160):
    if BENCH_PROVIDER == "openrouter" or "/" in model:
        return call_openrouter(model, messages, num_predict=num_predict)
    t0 = time.perf_counter()
    req = urllib.request.Request(
        OLLAMA_CHAT_URL,
        data=json.dumps(
            {
                "model": model,
                "messages": messages,
                "stream": False,
                "think": BENCH_THINK,
                "options": {"temperature": 0.0, "seed": 42, "num_predict": num_predict},
            }
        ).encode(),
        headers={"Content-Type": "application/json"},
    )
    with urllib.request.urlopen(req, timeout=90) as resp:
        data = json.loads(resp.read().decode())
    ms = (time.perf_counter() - t0) * 1000.0
    content = data.get("message", {}).get("content", "").strip()
    if not content:
        THINKING_FALLBACKS["n"] += 1
        content = data.get("message", {}).get("thinking", "").strip()
    in_tok = data.get("prompt_eval_count", 0)
    out_tok = data.get("eval_count", 0)
    return content, in_tok, out_tok, ms


def extract_chosen_tool(reply: str, known_ids):
    """Single scoring rule for every condition: the tool the *model* named.

    Prefer a parsed JSON `tool_id`; otherwise the earliest known tool id mentioned in the
    reply. Never falls back to the answer key or to the top search hit.
    """
    for m in re.finditer(r"\{[^{}]*\}", reply or ""):
        try:
            obj = json.loads(m.group(0))
        except ValueError:
            continue
        tid = obj.get("tool_id") if isinstance(obj, dict) else None
        if isinstance(tid, str) and tid in known_ids:
            return tid
    best, best_pos = None, None
    for tid in known_ids:
        pos = (reply or "").find(tid)
        if pos >= 0 and (best_pos is None or pos < best_pos or (pos == best_pos and len(tid) > len(best))):
            best, best_pos = tid, pos
    return best


VARIANT_SUFFIXES = ("_v1", "_v2", "_batch", "_stream", "_async")


def capability_of(tool_id):
    """Tool id without its variant suffix, e.g. filesystem_read_v2 -> filesystem_read."""
    for suf in VARIANT_SUFFIXES:
        if tool_id.endswith(suf):
            return tool_id[: -len(suf)]
    return tool_id


def score(chosen, task):
    """Returns (exact, capability, domain).

    Task intents do not name a variant, so `exact` is under-determined across the 5 variants;
    `capability` (right verb on the right domain, any variant) is the primary accuracy metric.
    """
    exact = chosen == task["expected_tool"]
    capability = bool(chosen) and capability_of(chosen) == capability_of(task["expected_tool"])
    domain = bool(chosen) and chosen.split("_")[0] == task["expected_domain"]
    return exact, capability, domain


def build_b0_context(tools_1000, expected_tool, size=100):
    """B0 = full schema dump at 100-tool scale containing the target AND its sibling variants.

    Retrieval conditions return all 5 variants of a capability, so B0 must too; otherwise exact-id
    accuracy is trivially easier for B0. Dumping all 1,000 schemas (~160k tokens) is infeasible.
    Remaining slots are deterministic distractors (stable hash order).
    """
    import hashlib

    cap = capability_of(expected_tool)
    siblings = [t for t in tools_1000 if capability_of(t["id"]) == cap]
    sib_ids = {t["id"] for t in siblings}
    distractors = sorted(
        (t for t in tools_1000 if t["id"] not in sib_ids),
        key=lambda t: hashlib.sha256((expected_tool + t["id"]).encode()).hexdigest(),
    )[: size - len(siblings)]
    pool = sorted(distractors + siblings, key=lambda t: hashlib.sha256(t["id"].encode()).hexdigest())
    return json.dumps([{"name": t["id"], "description": t["summary"], "parameters": t["input_schema"]} for t in pool])


def parse_category(reply, categories):
    """Category the model named: JSON {"category": ...} exact match, else the longest category name
    appearing in the reply. No fallback to the answer key; None if nothing matches."""
    for m in re.finditer(r"\{[^{}]*\}", reply or ""):
        try:
            obj = json.loads(m.group(0))
        except ValueError:
            continue
        cat = obj.get("category") if isinstance(obj, dict) else None
        if isinstance(cat, str) and cat in categories:
            return cat
    found = [c for c in categories if c in (reply or "").lower()]
    return max(found, key=len) if found else None


QUERY_SYSTEM_PROMPT = (
    "You are a tool-routing agent. Never answer the user's request yourself. "
    'Reply with ONLY a JSON object and no other text: {{"tool": "{tool}", "query": "<2-5 keywords>"}}\n'
    'Example:\nUser: perform upload on cloud_aws\nAssistant: {{"tool": "{tool}", "query": "s3 upload cloud"}}'
)


def parse_query(reply):
    """The search query the model wrote (JSON `query` field), or None if it did not write one."""
    for m in re.finditer(r"\{[^{}]*\}", reply or ""):
        try:
            obj = json.loads(m.group(0))
        except ValueError:
            continue
        q = obj.get("query") if isinstance(obj, dict) else None
        if isinstance(q, str) and q.strip():
            return q.strip()
    return None


def model_search_query(model, tool_name, intent):
    """Turn 1 of the two-call conditions: the MODEL writes the search query.

    Prompt validated with tools/diagnose_turn1.py (strict JSON + one example); the earlier
    free-form prompt produced a usable query 0/8 times, which was a harness defect, not a model one.
    """
    msgs = [
        {"role": "system", "content": QUERY_SYSTEM_PROMPT.format(tool=tool_name)},
        {"role": "user", "content": intent},
    ]
    reply, itok, otok, ms = call_ollama(model, msgs, num_predict=80)
    return msgs, reply, itok, otok, ms, parse_query(reply)
