#!/usr/bin/env python3
"""
Claude Code Stop hook: verify-before-done.
Reads Stop hook JSON from stdin. If `cwd` contains `test_store.py`, runs it
and blocks stopping unless it passes (unless `stop_hook_active` is already true).
"""
from __future__ import annotations

import json
import subprocess
import sys
from pathlib import Path


def main() -> int:
    raw = sys.stdin.read()
    if not raw.strip():
        sys.stderr.write("verify-before-done: empty stdin; expected Stop hook JSON\n")
        return 1

    try:
        payload = json.loads(raw)
    except json.JSONDecodeError as exc:
        sys.stderr.write(f"verify-before-done: malformed stdin JSON ({exc.msg})\n")
        return 1

    if not isinstance(payload, dict):
        sys.stderr.write("verify-before-done: stdin JSON must be an object\n")
        return 1

    # Prevent infinite continuation loops when Claude Code is already continuing
    # from a previous Stop hook block.
    if payload.get("stop_hook_active") is True:
        return 0

    cwd_raw = payload.get("cwd")
    if not isinstance(cwd_raw, str) or not cwd_raw.strip():
        sys.stderr.write("verify-before-done: missing valid 'cwd' in Stop payload\n")
        return 1

    cwd = Path(cwd_raw)
    test_file = cwd / "test_store.py"
    if not test_file.is_file():
        return 0

    try:
        proc = subprocess.run(
            [sys.executable, str(test_file)],
            cwd=str(cwd),
            capture_output=True,
            text=True,
            timeout=15,
        )
    except subprocess.TimeoutExpired:
        out = {
            "decision": "block",
            "reason": "Verification failed: test_store.py timed out after 15s. Fix the test before finishing.",
        }
        sys.stdout.write(json.dumps(out) + "\n")
        return 0

    if proc.returncode == 0:
        return 0

    tail = (proc.stderr or proc.stdout or "").strip().splitlines()
    summary = tail[-1] if tail else f"exit code {proc.returncode}"
    out = {
        "decision": "block",
        "reason": f"Verification failed: test_store.py exited {proc.returncode} ({summary}). Fix and re-run tests before finishing.",
    }
    sys.stdout.write(json.dumps(out) + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
