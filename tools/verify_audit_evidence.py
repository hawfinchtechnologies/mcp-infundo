#!/usr/bin/env python3
"""
CI & Evidence Verifier for docs/reports/PRODUCTION_READINESS_AUDIT.md (Gap G6).
Fails with non-zero exit code if:
  1. Any markdown file link in PRODUCTION_READINESS_AUDIT.md points to a missing file.
  2. Any Rust test (`test_*`) referenced in the audit doc does not exist in `cargo test --workspace -- --list`.
  3. Any checklist row marked `Verified` lacks a concrete test or artifact reference.
  4. The audit doc does not declare the commit it was verified against.
"""
import os
import re
import subprocess
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
AUDIT_DOC = os.path.join(ROOT, "docs/reports/PRODUCTION_READINESS_AUDIT.md")


def get_workspace_tests() -> set:
    out = subprocess.check_output(
        ["cargo", "test", "--workspace", "--", "--list"],
        cwd=ROOT,
        stderr=subprocess.DEVNULL,
    ).decode()
    tests = set()
    for line in out.splitlines():
        line = line.strip()
        if line.endswith(": test"):
            full_name = line[: -len(": test")]
            short_name = full_name.split("::")[-1]
            tests.add(full_name)
            tests.add(short_name)
    return tests


def main() -> int:
    if not os.path.exists(AUDIT_DOC):
        print(f"ERROR: Audit document missing at {AUDIT_DOC}", file=sys.stderr)
        return 1

    with open(AUDIT_DOC, "r", encoding="utf-8") as f:
        content = f.read()

    errors = []

    # 1. Verify commit declaration
    if not re.search(r"Verified Against Commit:\*\*\s*`[0-9a-f]{7,40}`", content):
        errors.append("Missing '**Verified Against Commit:** `<hash>`' header in audit doc.")

    # 2. Verify all markdown links exist on disk
    audit_dir = os.path.dirname(AUDIT_DOC)
    for match in re.finditer(r"\[([^\]]+)\]\(([^)]+)\)", content):
        label, target = match.group(1), match.group(2)
        if target.startswith("http://") or target.startswith("https://"):
            continue
        if target.startswith("file://"):
            path_part = target[len("file://") :].split("#")[0]
        else:
            path_part = os.path.normpath(os.path.join(audit_dir, target.split("#")[0]))
        if not os.path.exists(path_part):
            errors.append(f"Dangling file link [{label}]({target}) -> '{path_part}' does not exist.")

    # 3. Verify all referenced `test_*` identifiers exist in `cargo test --workspace -- --list`
    ws_tests = get_workspace_tests()
    referenced_tests = set(re.findall(r"`((?:[a-z0-9_]+::)*test_[a-z0-9_]+)`", content))
    if not referenced_tests:
        errors.append("No Rust unit/integration tests (`test_*`) referenced in audit doc.")
    for tname in sorted(referenced_tests):
        if tname not in ws_tests:
            errors.append(f"Referenced test `{tname}` not found in `cargo test --workspace -- --list`.")

    # 4. Verify 3-state table rows (`Verified`, `Implemented`, `Open`)
    verified_rows = 0
    for line in content.splitlines():
        if not line.strip().startswith("|") or "---" in line or "Status" in line:
            continue
        cols = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cols) >= 3 and cols[1] in ("Verified", "Implemented", "Open"):
            status = cols[1]
            evidence = cols[2]
            if status == "Verified":
                verified_rows += 1
                has_test = bool(re.search(r"`test_[a-z0-9_]+`", evidence))
                has_link = bool(re.search(r"\[[^\]]+\]\([^)]+\)", evidence))
                if not (has_test or has_link):
                    errors.append(f"Row marked 'Verified' without test or artifact link: {line}")

    if verified_rows == 0:
        errors.append("No three-state checklist rows found in PRODUCTION_READINESS_AUDIT.md.")

    if errors:
        print("AUDIT EVIDENCE VERIFICATION FAILED:", file=sys.stderr)
        for e in errors:
            print(f"  - {e}", file=sys.stderr)
        return 1

    print(
        f"Audit evidence verified: {verified_rows} Verified items, "
        f"{len(referenced_tests)} audit-referenced Rust tests confirmed (of {len({t.split("::")[-1] for t in ws_tests})} in workspace)."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
