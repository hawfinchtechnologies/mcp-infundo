# Changelog

All notable changes to **`mcp-infundo`** will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.25] - 2026-12-26

### Docs
- Added the `Listed on mcpservers.org` directory badge to `README.md` (`https://mcpservers.org/servers/hawfinchtechnologies/mcp-infundo`).

## [0.1.24] - 2026-12-26

### Added
- **Configurable & Per-Tool Output Caps (#10):**
  - Added `MCP_MAX_OUTPUT_BYTES` environment variable (defaults to `4096`; invalid or `0` values fall back to `4096`) and optional top-level `max_output_bytes` in `ServerConfigFile`.
  - Added optional per-tool `max_output_bytes` on `ToolNode` (static manifests) and `default_max_output_bytes` / `max_output_bytes_overrides` on `ChildServerConfig` (dynamic discovery), taking precedence over the global cap so read/list tools can return larger responses while keeping small tools bounded.
  - Added `PolicyEngine::shape_output_for_tool` (wired into `Dispatcher`) and regression test `test_configurable_and_per_tool_max_output_bytes`.

## [0.1.23] - 2026-12-26

### Fixed
- **Process-Group Cleanup (`mcp-dispatch`):** `PooledWorker::terminate` and `Drop` now send `SIGKILL` to the entire child process group (`-pgid`) on Unix before reaping the worker, ensuring grandchild processes (e.g., `node`/`python` servers launched via `npx`/`uvx`) are terminated cleanly on eviction, timeout, or shutdown. Regression test: `test_evict_kills_grandchild_process_group`.

### Added
- **Force-Restart Workers on `SIGHUP` and `refresh_tools` (`mcp-server`):** Added `DiscoveryManager::refresh_with_options(restart_workers, target_server)`. `SIGHUP` now force-restarts pooled workers even when `command`/`args`/`env` are unchanged, and `refresh_tools` now wires `server_id` and accepts `restart_workers: true`. Regression test: `test_refresh_with_restart_workers_respawns_unchanged_server`.

## [0.1.22] - 2026-12-25

### Fixed
- Built the synthetic Google API key fixture in `test_extended_secret_redaction_patterns` (`crates/mcp-policy/src/policy_hardening_test.rs`) dynamically instead of embedding a key-shaped string literal, clearing GitHub secret scanning alert #1.

## [0.1.21] - 2026-12-25

### Security
- Extended `redact_string_value` in `crates/mcp-policy/src/redact.rs` to detect JWTs (`eyJ...` 3-segment base64url), Google API keys (`AIza` + 35 chars), and Slack `xoxa-` / `xoxr-` / `xoxs-` tokens, with unit tests covering positive and negative cases (#11).
- Added a startup warning on non-Unix platforms (including Windows) in `check_manifest_permissions` (`crates/mcp-registry/src/loader.rs`) and documented the manual ACL requirement in `SECURITY.md` and `docs/THREAT_MODEL.md` (#16).

## [0.1.20] - 2026-12-20

### Added
- Live animated terminal demo GIF (`docs/assets/mcp-infundo-demo.gif`, 254 KB, captured against v0.1.19) embedded near the top of `README.md`.

## [0.1.19] - 2026-12-20

### Security
- **Fixed: schema `$ref` resolution could make the gateway open outbound connections or read local files.** The JSON Schema validator was built with its default `resolve-http` / `resolve-file` features, so a tool input schema (which comes from a downstream MCP server or manifest) containing `{"$ref": "http://..."}` or `{"$ref": "file://..."}` caused the gateway to issue an HTTP request or read a local file while validating arguments (SSRF / local file read primitive). External `$ref`s are no longer resolved and now fail closed. Affects v0.1.0-v0.1.18. Regression test: `test_external_schema_refs_are_not_resolved`.
- Upgraded `jsonschema` 0.28 -> 0.61 with `default-features = false` (drops the HTTP client stack, 162 -> 119 locked crates) and `sha2` 0.10 -> 0.11; merged Dependabot patch updates for `tokio`, `tracing`, `tracing-subscriber`.

## [0.1.18] - 2026-12-19

### Added
- Crate metadata (`description`, `repository`, `homepage`, `readme`, `keywords`, `categories`) for all workspace crates.
- Dependabot configuration (Cargo + GitHub Actions) and an issue-template `config.yml` pointing security reports at private vulnerability reporting.
- CI now enforces `cargo fmt --all -- --check`.
- README: CI and release badges, a prebuilt-binary install option, and a manifest-permission tip.

### Changed
- Ran `cargo fmt --all` across the workspace (CONTRIBUTING already required it) and re-split files that exceeded the 350-line limit: `policy_hardening_test.rs`, `stdio_exec.rs`, `discovery_swap_test.rs`, `discovery_live_test.rs`.
- `CONTRIBUTING.md`: corrected test locations and added the file-length check.

### Fixed
- README example config pointed at a non-existent `tools_1000.json`; it now uses `benches/data/1000_tools_manifest.json`.

## [0.1.17] - 2026-12-19

### Changed
- Regenerated `docs/assets/mcp-infundo-social-preview.png` (1280x640): corrected the stale "mcp-funnel" name to `mcp-infundo` and replaced the best-case "94.2% vs 71.2%" accuracy stat with the consistent "-77-81% per-task tokens (5 models)" result, matching the README.

## [0.1.16] - 2026-12-19

### Security
- Removed hardcoded default Langfuse public/secret keys from `tools/telemetry.py`, `tools/run_all_benchmarks.py`, `benchmarks/benchmark_ab_comparison.py` and `benchmarks/eval_real_mcp.py`; credentials must now come from `LANGFUSE_PUBLIC_KEY` / `LANGFUSE_SECRET_KEY` (telemetry is skipped when unset). **Rotate any Langfuse keys that were ever used with these defaults.**
- CI workflow now runs with read-only `contents: read` token permissions.

### Changed
- Public-release cleanup: replaced the internal GitLab clone URL with the GitHub URL, removed absolute local paths (`/home/...`) from docs and recorded benchmark artifacts, fixed dangling documentation links, tracked the small result artifacts the reports link to, and stopped tracking internal `.agent-tasks/` notes.

## [0.1.15] - 2026-12-18

### Added
- Benchmark results for `google/gemma-4-26b-a4b-it` and `qwen/qwen3.5-9b` (102 tasks each, via OpenRouter) in `benches/results/`.
- Cross-model summary table with paired McNemar tests in `README.md`.

### Changed
- Rewrote the README headline, "At a Glance" and benchmark interpretation to match the five-model evidence: consistent 77-81% token reduction; significant accuracy gain over a full schema dump only on weaker models; no consistent accuracy advantage over simple client-side search.
- `benchmarks/suite_common.py` now raises a clear error (with the manifest-permission hint) when the proxy exits during startup.

## [0.1.14] - 2026-12-17

### Changed
- `tools/generate_license_audit.py` now auto-detects the Cargo workspace (157 components for this repo), treats workspace members as first-party, resolves `A OR B` license expressions to the least restrictive option (fixes a false "strong copyleft" flag on `r-efi`), and drops the OmniSCADA-specific Go/Python/Tauri entries. The HTML template is now project-agnostic. Generated `dist/` and `public/` reports are git-ignored.
- `tools/verify_audit_evidence.py` now reports audit-referenced tests versus the total workspace test count.

### Fixed
- Corrected stale test counts in `README.md` and `CONTRIBUTING.md` (now 49).

## [0.1.13] - 2026-12-17

### Security
- `PolicyEngine::check_args_allowed` now also blocks combined short-flag clusters that carry inline-code flags (e.g. `-ec`, `-Ic`).
- `redact_secrets` no longer redacts numeric/boolean values under `token`-style keys (`max_tokens`, `token_count`), eliminating a false positive; string secrets are still redacted.

### Changed
- Split files above the 350-line limit: `mcp-dispatch` (`worker.rs`, `stdio_probe_test.rs`), `mcp-server` integration tests (`tests/common`, `discovery_reload_test.rs`), `benchmarks/suite_skeptical_gaps.py` (`suite_common.py`, `suite_llm.py`) and `tools/run_comprehensive_e2e.py` (`e2e_common.py`, `e2e_scenarios_a.py`, `e2e_scenarios_b.py`). Public entry points are unchanged.

### Added
- `tools/check_file_length.py` (350-line limit check) and `tools/generate_license_audit.py` with its HTML template.

## [0.1.12] - 2026-12-17

### Security
- **Dependency Security Updates (`Cargo.lock`):**
  - Updated `serde_json` (`1.0.154` -> `1.0.157`) to resolve `RUSTSEC-2026-0649`, `RUSTSEC-2026-0650`, and `RUSTSEC-2026-0659`.
  - Updated `url` (`2.5.8` -> `2.5.9`) and `form_urlencoded` (`1.2.2` -> `1.2.3`) to resolve `RUSTSEC-2026-0592`.
  - Updated `serde` / `serde_core` / `serde_derive` (`1.0.229` -> `1.0.230`) and `pin-project-lite` (`0.2.17` -> `0.2.19`) to clear yanked-crate warnings.
- **Policy & Output Hardening (`mcp-policy`):**
  - Hardened `PolicyEngine::check_args_allowed` in `crates/mcp-policy/src/engine.rs` to also block `flag=value` inline-code argument forms (e.g., `--eval=...`, `-c=...`).
  - Hardened `wrap_untrusted_output` in `crates/mcp-policy/src/redact.rs` to escape `<untrusted_tool_output` and `</untrusted_tool_output` case-insensitively.
  - Added regression test `test_hardened_inline_code_args_and_tag_escaping` in `crates/mcp-policy/src/policy_test.rs`.

## [0.1.11] - 2026-11-05

### Added
- **Windows x86_64 Support (`x86_64-pc-windows-msvc`):**
  - Added Windows runner and build target to the GitHub Actions multi-platform release workflow (`.github/workflows/release.yml`).
  - Added automated ZIP archive packaging for Windows release deliverables (`mcp-infundo-windows-x86_64.zip`).
  - Fixed non-Unix path warning in `crates/mcp-registry/src/loader.rs` for `check_manifest_permissions`.


## [0.1.10] - 2026-11-05

### Fixed
- **CI / Release Matrix:**
  - Migrated `x86_64-apple-darwin` release build runner from retired/deprecated `macos-13` (Intel) to `macos-latest` (Apple Silicon), resolving runner queue starvation and build hangs on GitHub Actions.


## [0.1.9] - 2026-11-05

### Changed
- **Rebrand to `mcp-infundo`:**
  - Renamed primary binary target from `mcp-funnel` to `mcp-infundo` (`cargo run --bin mcp-infundo`) to avoid namespace collisions on crates.io and GitHub.
  - Updated all documentation, asset references, CI release workflow, and integration tests to reference `mcp-infundo`.


## [0.1.8] - 2026-11-05

### Added
- **Comprehensive E2E Benchmark Suite & Report:**
  - Added automated runner [`tools/run_comprehensive_e2e.py`](tools/run_comprehensive_e2e.py) and report [`docs/reports/COMPREHENSIVE_E2E_REPORT.md`](docs/reports/COMPREHENSIVE_E2E_REPORT.md) validating all 6 production scenarios: real `@modelcontextprotocol/server-filesystem` aggregation via Claude Code and local Ollama (`gemma4:e4b`), zero-trust risk ceiling and secret redaction (`sk-`, `AKIA`), live schema quarantine, timeout worker eviction & circuit isolation, 500 KB context budget truncation, and official MCP Inspector conformance (`@modelcontextprotocol/inspector --cli`).
  - Added background idle child process reaper (`StdioChildAdapter::spawn_idle_reaper`) and RAII `PendingGuard` on child JSON-RPC requests.
  - Added runtime wiring of `ServerConfigFile.allowed_commands` and `max_risk_level` into `PolicyEngine`.

### Fixed
- **Portability & UTF-8 Safety:**
  - Eliminated hardcoded absolute paths and machine usernames across manifests (`1000_tools_manifest.json`) and test harnesses, making the package completely portable for public deployment.
  - Fixed character-boundary slicing in `bigram_similarity` and `redact_string_value` to prevent UTF-8 panics on multi-byte characters.
  - Eliminated duplicate raw output blocks in `execute_tool`, returning a single secure `<untrusted_tool_output>` block and cutting response token footprint in half.
  - Added parameter alias support (`"params"` or `"arguments"`) in `execute_tool`.


### Added
- **Dynamic Child Server Discovery (`feat-dynamic-tool-discovery`):**
  - **`mcp-core`:** Added `ChildServerConfig`, `ServerConfigFile` (supporting both Claude Desktop `mcpServers` and native Funnel `servers` keys), `DiscoveredTool` models, ID and tool name validators (`validate_server_id`, `validate_tool_name`), and explicit `ToolNode.remote_name` with serde defaults.
  - **`mcp-policy`:** Added pre-probe server configuration policy validation (`validate_server_config`) checking command allowlists and blocking shell wrappers and inline code flags (`-c`, `--eval`). Discovered tools default fail-closed to `RiskLevel::StateChanging` with operator overrides (`default_risk_level`, `risk_overrides`) and opt-in `trust_annotations`.
  - **`mcp-dispatch`:** Implemented `probe_tools` on `StdioChildAdapter` with JSON-RPC handshake (`initialize` -> `notifications/initialized` -> paginated `tools/list` up to 10 pages), bounded timeouts (`MCP_PROBE_TIMEOUT_MS`, default 10s), tool count caps (200), schema size bounds (64 KiB), and metadata sanitization. Spawns workers into the warm connection pool for persistent zero-cold-start reuse. Added `probe_server` and `evict_server` on `Dispatcher`.
  - **`mcp-registry`:** Added `Registry::from_tools(iter)` for lock-free off-lock index construction, `load_server_config_from_file` in `loader.rs` with Unix file permission validation (`0600`/`0644`).
  - **`mcp-server`:** Implemented `DiscoveryManager` in `src/discovery.rs` featuring single-flight serialization, concurrent probing with per-server failure isolation, sub-microsecond atomic pointer swapping, schema change quarantine (unless `MCP_ACCEPT_SCHEMA_CHANGES=1`), automatic background file modification watcher (2s polling debounced), and Unix `SIGHUP` reload handlers. Added support for `MCP_CONFIG_PATH` (making `MCP_MANIFEST_PATH` optional) with bounded startup discovery (`MCP_STARTUP_DISCOVERY_MS`, default 15s).
  - **Integration Test Suite:** Added end-to-end integration tests in `crates/mcp-server/tests/discovery_test.rs` covering configuration parsing, handshake probing, namespacing, warm pool execution, schema change quarantine, server eviction, and sub-millisecond retrieval latency assertions (`p50 <= 0.5 ms`) during registry swaps.

## [0.1.6] - 2026-11-04

### Fixed
- **Diagram Geometry & Typography Spacing (`docs/assets/`):**
  - **`mcp-infundo-benchmarks.svg` (Panel 1):** Resolved border collision where the bottom stroke of the green highlight card (`P: mcp-infundo`) sat directly on top of the percentage scale labels (`0%`, `25%`, `50%`, `75%`, `100%`). Compacted baseline bar spacing, elevated Row 5, and introduced a dedicated horizontal baseline axis with tick marks and generous bottom margins (`34px` bottom padding).
  - **`mcp-infundo-benchmarks.svg` (Legend Pills):** Expanded width and internal padding of the model legend pills (`e4b (N=102)`, `12b (N=52)`, `4.1-mini (N=52)`) so text and closing parentheses do not touch pill borders.
  - **`mcp-infundo-sequence.svg`:** Left-aligned and padded the `1. Surface Discovery` segment label with a clean background mask to match segments 2 and 3 and eliminate proximity to the dashed lane boundary.

## [0.1.5] - 2026-11-04

### Changed
- **Visual Design & Diagrams (Light Mode & Benchmark Layout Refresh):**
  - Completely redesigned `docs/assets/mcp-infundo-benchmarks.svg` to a clean light-mode dashboard (`#FFFFFF` cards on `#F8FAFC` background) with unconstrained typography, eliminating cramped text, squished bars, and legend overlap across all 3 evaluated models (`gemma4:e4b`, `gemma4:12b`, and `openai/gpt-4.1-mini`).
  - Switched all visual assets in `docs/assets/` to crisp light theme backgrounds:
    - `docs/assets/mcp-infundo-logo.svg`: Clean white squircle with vibrant radial rainbow aura and deep hex shield.
    - `docs/assets/mcp-infundo-banner.svg`: Clean `#F8FAFC` hero background with light grid, high-contrast tool cards, and vivid orange-to-cyan funnel core.
    - `docs/assets/mcp-infundo-architecture.svg`: Switched architecture diagram to light mode theme (`#f8fafc` background, slate borders, light component fills).
    - `docs/assets/mcp-infundo-sequence.svg`: Switched 2-turn lifecycle sequence diagram to light mode theme (`#f8fafc` background, slate lanes, high-contrast messages).

## [0.1.4] - 2026-11-04

### Added
- **Frontier Commercial Model Benchmark (`openai/gpt-4.1-mini` via OpenRouter, $N=52$):**
  - Added `.env` loading and OpenRouter (`https://openrouter.ai/api/v1/chat/completions`) support to `benchmarks/suite_skeptical_gaps.py`, plus `.env.example` and `.gitignore` protection for `.env`.
  - Recorded full 5-baseline (`B0–B3 + P`) evaluation on `openai/gpt-4.1-mini` ($N=52$ tasks) in `benches/results/skeptical_gaps_metrics_gpt41_mini.json`: `mcp-infundo` (`P`) achieves **`92.3%` capability accuracy** (`98.1%` domain accuracy) vs `84.6%` on `B0`, while reducing per-task API tokens by **`81.0%`** (`5,565` $\rightarrow$ `1,056` tokens) and cutting `p95` tail latency by **`2.7×`** (`16.01s` $\rightarrow$ `5.95s`).
  - Updated `docs/assets/mcp-infundo-benchmarks.svg`, `README.md`, and `docs/reports/BENCHMARK_REPORT.md` to display all three evaluated models (`gemma4:e4b`, `gemma4:12b`, and `openai/gpt-4.1-mini`).

## [0.1.3] - 2026-11-04

### Added
- **Benchmark Visual Dashboard (`docs/assets/mcp-infundo-benchmarks.svg`):**
  - Added a 4-panel SVG benchmark chart suite visualizing `B0–B3 + P` capability accuracy (`gemma4:e4b` $N=102$ & `gemma4:12b` $N=52$), upfront `tools/list` token compression (`162,681` / `15,005` $\rightarrow$ `106 tokens`), end-to-end latency speedup (`3.1×–3.8×`), BM25 + synonym `Recall@k` curve (`99.0%` at $k=5$), and persistent `StdioChildAdapter` warm pool overhead (`0.275 ms` p50 vs `79.26 ms` cold spawn).
  - Embedded the benchmark chart dashboard into `README.md` and `docs/reports/BENCHMARK_REPORT.md` alongside the full statistical tables.

## [0.1.2] - 2026-11-04

### Changed
- **Visuals & Architecture Diagrams (`docs/assets/`):**
  - Fixed top SVG filter bounding-box clipping (`filterUnits="userSpaceOnUse"` with negative margins) on the `mcp-infundo` badge in `docs/assets/mcp-infundo-banner.svg`.
  - Replaced Mermaid code blocks in `README.md` and `docs/ARCHITECTURE.md` with standalone, layout-verified vector architecture and sequence diagrams (`docs/assets/mcp-infundo-architecture.svg` and `docs/assets/mcp-infundo-sequence.svg`).

## [0.1.1] - 2026-11-04

### Added
- **Brand & CLI Binary (`mcp-infundo`):**
  - Added primary `mcp-infundo` binary target (`crates/mcp-server/src/bin/mcp-infundo.rs`) alongside `mcp-server`.
  - Added SVG logo (`docs/assets/mcp-infundo-logo.svg`), animated SVG hero banner (`docs/assets/mcp-infundo-banner.svg`), interactive WebGL 3D funnel visualizer (`docs/assets/webgl-hero.html`), and `1280×640` social preview card (`docs/assets/mcp-infundo-social-preview.png`).
  - Added `docs/ARCHITECTURE.md`, `CONTRIBUTING.md`, `SECURITY.md`, `CODE_OF_CONDUCT.md`, `LICENSE` (`Apache-2.0`), `tools/bump_version.sh`, and GitHub issue/PR templates.
  - Added full multi-baseline benchmark artifacts (`gemma4:e4b` $N=102$ and `gemma4:12b` $N=52$), `tools/analyze_benchmark.py`, and `tools/diagnose_turn1.py`.

## [0.1.0] - 2026-11-04

### Added
- **Core Two-Tool MCP Gateway (`mcp-server`):**
  - Exposes `search_tool` and `execute_tool` (`~106 tokens` upfront footprint) over concurrent JSON-RPC 2.0 `stdio` transport (up to 64 in-flight requests).
  - Full MCP `2024-11-05` lifecycle support (`initialize`, `notifications/initialized`, `ping`, `tools/list`, `tools/call`) with `isError: true` recoverable tool error formatting.
- **In-Memory Tool Graph & BM25 Retrieval (`mcp-registry`):**
  - Arena-allocated category tree (`Vec<CategoryNode>`) and field-weighted BM25 inverted index (`id/name: 5.0×`, `aliases: 4.0×`, `tags: 3.5×`, `category_path: 2.5×`, `summary: 1.5×`).
  - Query normalization, camelCase/snake_case splitting, synonym expansion, category fallback, and closest tool-ID suggestions on execution misses.
  - Compact schema pruner (`schema.rs`) and SHA-256 `schema_hash` verification (`compute_schema_hash`) with Unix manifest file-mode checks (`mode & 0o022 == 0`).
- **Fail-Closed Zero-Trust Policy Engine (`mcp-policy`):**
  - Default-deny canonical command allowlist (`MCP_ALLOWED_COMMANDS`) with unconditional shell/wrapper (`sh`, `bash`, `env`, `sudo`, etc.) and inline-code flag (`-c`, `-e`, `--eval`) blocking.
  - Least-privilege risk ceiling (`MCP_MAX_RISK_LEVEL`, default `readonly`) and per-tool token-bucket rate limiter (`MCP_RATE_LIMIT_PER_MIN`, default `600/min`).
  - JSON Schema argument validation (`jsonschema`), 4 KB response budget truncation, recursive key/value secret redaction (`sk-`, `ghp_`, `AKIA`, `Bearer`, PEM blocks), and `<untrusted_tool_output>` prompt-injection delimiters.
- **Persistent Child Process Pool & Resilience (`mcp-dispatch` & `mcp-core`):**
  - `StdioChildAdapter` persistent worker pool (`0.275 ms` p50 warm latency vs `79.26 ms` cold spawn) with `env_clear()`, isolated Unix process groups (`process_group(0)`), `kill_on_drop(true)`, background `stderr` draining, and JSON-RPC ID demultiplexing.
  - 16 MB bounded line reader (`read_bounded_line`) across both client `stdin` and child `stdout`.
  - Global concurrency semaphore (`MCP_MAX_CONCURRENCY`), idempotent-only retries (`Safe`/`Readonly`), per-backend `CircuitBreaker`, and structured `mcp_audit` telemetry.
- **Multi-Baseline Evaluation & CI Audit Verification (`benchmarks/` & `tools/`):**
  - Five-baseline evaluation runner (`B0–B3 + P`) in `benchmarks/suite_skeptical_gaps.py` with Wilson 95% confidence intervals and paired two-sided exact McNemar tests (`tools/analyze_benchmark.py`).
  - Automated audit evidence verifier (`tools/verify_audit_evidence.py`) enforced in `.github/workflows/ci.yml`.
