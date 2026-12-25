# Security Policy

`mcp-infundo` acts as a **zero-trust execution gateway** between untrusted LLM client requests and local or remote Model Context Protocol (MCP) tool backends. Security is a first-class invariant of this repository.

For the full architectural threat analysis, trust boundaries, and residual risk ledger, see [`docs/THREAT_MODEL.md`](docs/THREAT_MODEL.md).

---

## Supported Versions

| Version | Supported |
| :--- | :---: |
| `0.1.x` (`main`) | ✅ |

---

## Reporting a Vulnerability

**Please do NOT report security vulnerabilities through public GitHub issues, discussions, or pull requests.**

Instead, please report suspected vulnerabilities privately using one of the following channels:

1. **GitHub Private Vulnerability Reporting:** Use the **"Report a vulnerability"** button under the repository's **Security → Advisories** tab.
2. **What to Include:**
   - The affected crate(s) (`mcp-core`, `mcp-registry`, `mcp-policy`, `mcp-dispatch`, or `mcp-server`) and commit SHA.
   - Step-by-step reproduction instructions or a minimal proof-of-concept test case.
   - The security boundary bypassed (e.g., command allowlist bypass, manifest permission check bypass, schema validation bypass, secret redaction bypass, or framing DoS).

### Response SLA
- **Acknowledgment:** Within **48 hours** of submission.
- **Triage & Mitigation Plan:** Within **5 business days**.
- **Coordinated Disclosure:** Once a fix and regression test are merged and verified in CI (`python3 tools/verify_audit_evidence.py`).

---

## Security Invariants Enforced by Default

Any bypass of the following mechanisms is treated as a high-severity security defect:

1. **Default-Deny Canonical Command Execution (`mcp-policy`)**
   - When `MCP_ALLOWED_COMMANDS` is unset, **all** `stdio` child executions are denied.
   - Allowed commands are canonicalized via `std::fs::canonicalize` and matched against canonical absolute paths (basename matching is never permitted).
   - Shells and command wrappers (`sh`, `bash`, `zsh`, `dash`, `fish`, `cmd`, `powershell`, `pwsh`, `env`, `sudo`, `su`, `nohup`, `xargs`, `strace`, `lldb`, `gdb`) and inline-code execution flags (`-c`, `-e`, `--eval`, `--exec`) are permanently blocked even if explicitly listed in `MCP_ALLOWED_COMMANDS`.
2. **Manifest Integrity & Anti-Rug-Pull Pinning (`mcp-registry`)**
   - On Unix platforms, startup refuses any manifest file that is group- or world-writable (`mode & 0o022 != 0`).
   - On non-Unix platforms (including Windows), OS-level permission checks are not enforced automatically; startup logs a warning and operators must restrict manifest/config ACLs manually.
   - Tool definitions with a `schema_hash` field are verified against their canonical SHA-256 digest (`name`, `summary`, `risk_level`, `input_schema`, `backend`) prior to registration. Setting `MCP_REQUIRE_SCHEMA_HASH=1` rejects any unpinned tool.
3. **Least-Privilege Risk Ceiling & Rate Limiting (`mcp-policy`)**
   - Default maximum risk tier is `readonly` (`MCP_MAX_RISK_LEVEL`). Tools marked `state_changing`, `destructive`, or `critical` are blocked unless explicitly authorized by operator configuration.
   - Per-tool token-bucket rate limiting (`MCP_RATE_LIMIT_PER_MIN`, default `600/min`) and global dispatch concurrency caps (`MCP_MAX_CONCURRENCY`, default `8`) protect backend resources.
4. **Child Environment Scrubbing & Bounded I/O (`mcp-dispatch` & `mcp-core`)**
   - Child `stdio` workers spawn with `env_clear()`, inheriting only safe system variables (`PATH`, `HOME`, `USER`, `LANG`, `LC_ALL`, `TERM`, `TMPDIR`, `NODE_PATH`) plus explicit `env` keys declared in the verified manifest.
   - Both client `stdin` and child `stdout` enforce a hard **16 MB** line cap (`read_bounded_line`) prior to JSON deserialization.
5. **Secret Redaction & Indirect Prompt-Injection Containment (`mcp-policy`)**
   - Tool outputs are truncated to a **4 KB** context budget, recursively scrubbed for sensitive keys and secret patterns (`sk-`, `ghp_`, `gho_`, `xox{a,b,p,r,s}-`, `AIza`, `AKIA`/`ASIA`, JWTs, `Bearer`, PEM private keys), and wrapped in `<untrusted_tool_output>` delimiters with closing-tag breakout neutralization.
   - Structured `mcp_audit` log events never log raw tool arguments or raw tool outputs at `INFO` level.
