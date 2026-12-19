#!/usr/bin/env python3
"""Fail if any source file exceeds the maximum allowed line count (default 350)."""
import pathlib
import sys

MAX_LINES = 350
EXTS = {".rs", ".py", ".ts", ".tsx", ".js", ".sh"}
SKIP_DIRS = {"target", ".git", "node_modules", "__pycache__", "dist"}

root = pathlib.Path(__file__).resolve().parent.parent
bad = []
for path in root.rglob("*"):
    if path.suffix not in EXTS or any(p in SKIP_DIRS for p in path.parts):
        continue
    n = sum(1 for _ in path.open(encoding="utf-8", errors="ignore"))
    if n > MAX_LINES:
        bad.append((n, path.relative_to(root)))
for n, p in sorted(bad, reverse=True):
    print(f"{p}: {n} lines (max {MAX_LINES})")
sys.exit(1 if bad else 0)
