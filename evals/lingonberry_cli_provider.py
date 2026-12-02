#!/usr/bin/env python3
"""Promptfoo custom provider calling the compiled `lingonberry-core brief` binary."""

from __future__ import annotations

import os
import shutil
import subprocess
from typing import Any


def _resolve_binary() -> str:
    env_bin = os.environ.get("LINGONBERRY_CORE_BIN")
    if env_bin and os.path.isfile(env_bin):
        return env_bin
    for candidate in (
        os.path.join(os.path.dirname(__file__), "..", "core", "target", "release", "lingonberry-core"),
        "/Applications/Lingonberry Router.app/Contents/MacOS/lingonberry-core",
        shutil.which("lingonberry-core") or "",
    ):
        if candidate and os.path.isfile(candidate):
            return candidate
    raise FileNotFoundError(
        "lingonberry-core binary not found. Build core first (`cargo build --release --locked`) or set LINGONBERRY_CORE_BIN."
    )


def call_api(prompt: str, options: dict[str, Any] | None = None, context: dict[str, Any] | None = None) -> dict[str, Any]:
    config = (options or {}).get("config", {})
    use_rerank = bool(config.get("rerank", False))
    bin_path = _resolve_binary()

    cmd = [bin_path, "brief", prompt]
    if use_rerank:
        cmd.append("--rerank")

    env = os.environ.copy()
    if config.get("lingonberry_home"):
        env["LINGONBERRY_HOME"] = str(config["lingonberry_home"])

    proc = subprocess.run(cmd, capture_output=True, text=True, env=env, timeout=20)
    if proc.returncode != 0:
        return {"error": proc.stderr.strip() or f"exit {proc.returncode}"}

    return {"output": proc.stdout.strip()}
