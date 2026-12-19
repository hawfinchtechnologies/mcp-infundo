#!/usr/bin/env bash
# Environment for running the benchmarks against the hardened proxy.
# Usage: source tools/bench_env.sh
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export MCP_MANIFEST_PATH="${MCP_MANIFEST_PATH:-$ROOT/benches/data/1000_tools_manifest.json}"
# Executables the stdio backends in the manifest may run (resolved to absolute paths by the proxy).
FS_SERVER="$(command -v mcp-server-filesystem || true)"
export MCP_ALLOWED_COMMANDS="${MCP_ALLOWED_COMMANDS:-$FS_SERVER}"
