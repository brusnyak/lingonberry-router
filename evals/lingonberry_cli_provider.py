#!/usr/bin/env python3
"""Promptfoo custom provider and fixture helper calling the compiled `lingonberry-core brief` binary."""

from __future__ import annotations

import atexit
import json
import os
import shutil
import subprocess
import tempfile
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent
CATALOG_PATH = ROOT / "catalog_fixture.json"
REPO_ROOT = ROOT.parent

_CACHED_ENVS: dict[bool, tuple[Path, Path, Path]] = {}


def _cleanup_cached() -> None:
    for root_dir, _, _ in _CACHED_ENVS.values():
        shutil.rmtree(root_dir, ignore_errors=True)
    _CACHED_ENVS.clear()


atexit.register(_cleanup_cached)


def resolve_binary() -> str:
    env_bin = os.environ.get("LINGONBERRY_CORE_BIN")
    if env_bin and os.path.isfile(env_bin):
        return env_bin
    for candidate in (
        REPO_ROOT / "core" / "target" / "debug" / "lingonberry-core",
        REPO_ROOT / "core" / "target" / "release" / "lingonberry-core",
        Path("/Applications/Lingonberry Router.app/Contents/MacOS/lingonberry-core"),
    ):
        if candidate.is_file():
            return str(candidate)
    which_bin = shutil.which("lingonberry-core")
    if which_bin and os.path.isfile(which_bin):
        return which_bin
    raise FileNotFoundError(
        "lingonberry-core binary not found. Build core first (`cargo build --locked --manifest-path core/Cargo.toml`) or set LINGONBERRY_CORE_BIN."
    )


def _isolated_env(home_dir: Path, lb_home: Path, use_rerank: bool) -> dict[str, str]:
    env = os.environ.copy()
    env["HOME"] = str(home_dir)
    env["LINGONBERRY_HOME"] = str(lb_home)
    if not use_rerank:
        for k in list(env.keys()):
            if k == "NVIDIA_API_KEY" or k.startswith("NIM_"):
                env.pop(k, None)
    return env


def _materialize_fixture_item(vault_dir: Path, item: dict[str, Any]) -> None:
    rel_path = item.get("skill_path") or f"skills/{item['name']}/SKILL.md"
    dest = vault_dir / rel_path
    dest.parent.mkdir(parents=True, exist_ok=True)

    if dest.suffix == ".json":
        manifest = {
            "name": item["name"],
            "kind": item.get("kind", "hook"),
            "description": item.get("description", ""),
            "aliases": item.get("aliases", []),
            "tags": item.get("tags", []),
        }
        if item.get("invocation"):
            manifest["invocation"] = item["invocation"]
        if item.get("gate"):
            manifest["gate"] = item["gate"]
        dest.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
        return

    lines = [
        "---",
        f"name: {json.dumps(item['name'])}",
        f"kind: {json.dumps(item.get('kind', 'skill'))}",
        f"description: {json.dumps(item.get('description', ''))}",
        f"tags: {json.dumps(item.get('tags', []))}",
        f"aliases: {json.dumps(item.get('aliases', []))}",
    ]
    if item.get("invocation"):
        lines.append(f"invocation: {json.dumps(item['invocation'])}")
    if item.get("gate"):
        lines.append(f"gate: {json.dumps(item['gate'])}")
    lines.extend(["---", "", item.get("description", ""), ""])
    dest.write_text("\n".join(lines), encoding="utf-8")


def prepare_fixture_home(
    catalog_path: Path = CATALOG_PATH,
    use_rerank: bool = False,
    bin_path: str | None = None,
) -> tuple[Path, Path, Path]:
    resolved_bin = bin_path or resolve_binary()
    catalog = json.loads(catalog_path.read_text(encoding="utf-8"))

    root_dir = Path(tempfile.mkdtemp(prefix="lingonberry-eval-"))
    home_dir = root_dir / "home"
    lb_home = root_dir / "lb_home"
    vault_dir = root_dir / "vault"
    home_dir.mkdir(parents=True, exist_ok=True)
    lb_home.mkdir(parents=True, exist_ok=True)
    vault_dir.mkdir(parents=True, exist_ok=True)

    for item in catalog:
        _materialize_fixture_item(vault_dir, item)

    cfg = {
        "port": 8799,
        "default_worker": "pi",
        "max_inflight_per_key": 3,
        "rpm_per_key": 30,
        "cooldown_s": 60,
        "lease_wait_s": 30,
        "excluded_agents": ["cline", "claude"],
        "skill_vault_paths": [str(vault_dir)],
        "user_asset_roots": [],
        "rerank_enabled": bool(use_rerank),
    }
    (lb_home / "config.json").write_text(json.dumps(cfg, indent=2) + "\n", encoding="utf-8")

    env = _isolated_env(home_dir, lb_home, use_rerank)
    proc = subprocess.run(
        [resolved_bin, "skills", "index"],
        capture_output=True,
        text=True,
        env=env,
        timeout=30,
    )
    if proc.returncode != 0:
        shutil.rmtree(root_dir, ignore_errors=True)
        raise RuntimeError(f"`lingonberry-core skills index` failed ({proc.returncode}): {proc.stderr.strip()}")

    return root_dir, home_dir, lb_home


def run_brief(
    bin_path: str,
    prompt: str,
    home_dir: Path,
    lb_home: Path,
    use_rerank: bool = False,
) -> tuple[str, dict[str, Any]]:
    cmd = [bin_path, "brief", prompt]
    if use_rerank:
        cmd.append("--rerank")
    env = _isolated_env(home_dir, lb_home, use_rerank)
    proc = subprocess.run(cmd, capture_output=True, text=True, env=env, timeout=20)
    if proc.returncode != 0:
        raise RuntimeError(f"`lingonberry-core brief` failed ({proc.returncode}): {proc.stderr.strip()}")
    raw = proc.stdout.strip()
    return raw, json.loads(raw)


def call_api(
    prompt: str,
    options: dict[str, Any] | None = None,
    context: dict[str, Any] | None = None,
) -> dict[str, Any]:
    config = (options or {}).get("config", {})
    use_rerank = bool(config.get("rerank", False))
    bin_path = resolve_binary()

    if config.get("lingonberry_home"):
        lb_home = Path(str(config["lingonberry_home"]))
        home_dir = Path(str(config.get("home_dir") or lb_home.parent))
    else:
        if use_rerank not in _CACHED_ENVS:
            _CACHED_ENVS[use_rerank] = prepare_fixture_home(
                CATALOG_PATH, use_rerank=use_rerank, bin_path=bin_path
            )
        _, home_dir, lb_home = _CACHED_ENVS[use_rerank]

    try:
        raw, _ = run_brief(bin_path, prompt, home_dir, lb_home, use_rerank=use_rerank)
        return {"output": raw}
    except Exception as exc:
        return {"error": str(exc)}
