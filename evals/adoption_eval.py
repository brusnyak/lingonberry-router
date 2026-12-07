#!/usr/bin/env python3
"""Adoption eval: does an agent discover and call the router on its own?

Headless client, scratch cwd, router registered ONLY through MCP (its `instructions` field), no hook
injection where the client allows isolating it. A case triggers when `lingonberry-core mcp` logs an
lb_* call from that client (~/.lingonberry/logs/mcp-calls.jsonl). Prompts never mention the router.
Method follows agentskills.io: should/should-not queries, near-miss negatives, 3 runs, pass at rate > 0.5.

  python3 evals/adoption_eval.py --client claude [--split val|train|all] [--runs 1] [--limit N]
Exit 0 only if should-trigger >= 0.8 and false-trigger <= 0.1 (the M2 gate)."""
import argparse, json, os, shutil, subprocess, sys, tempfile, time
from pathlib import Path

ROOT = Path(__file__).resolve().parent
HOME = Path.home()
BIN = os.environ.get("LINGONBERRY_CORE_BIN") or str(ROOT.parent / "core/target/debug/lingonberry-core")
# The eval runs its OWN daemon on a private port and home so it tests this build, never the owner's state.
LB_HOME = Path(tempfile.mkdtemp(prefix="lb-adopt-home-"))
LOG = LB_HOME / "logs" / "mcp-calls.jsonl"
MCP = {"mcpServers": {"lingonberry-router": {"command": BIN, "args": ["mcp"], "env": {"LINGONBERRY_HOME": str(LB_HOME)}}}}
TIMEOUT = int(os.environ.get("ADOPTION_TIMEOUT", "150"))


REALISTIC = False  # --realistic: owner's full config (all MCP servers, hooks, instructions), real daemon
SKILL = False  # --skill: also install the Agent Skill (second discovery channel)
SKILL_SRC = ROOT.parent / "packaging" / "skills" / "lingonberry-router"
MODEL = ""  # optional --model override (e.g. openrouter/google/gemma-4-31b-it:free)


def cmd_for(client: str, prompt: str, work: Path, env: dict) -> list[str]:
    if client == "claude" and REALISTIC:
        # Exactly what a normal session sees: every MCP server, hooks, CLAUDE.md. Plan mode keeps it read-only.
        return ["claude", "-p", prompt, "--max-turns", "4", "--permission-mode", "plan"]
    if client == "claude":
        cfg = work / "mcp.json"; cfg.write_text(json.dumps(MCP))
        if SKILL: shutil.copytree(SKILL_SRC, work / ".claude" / "skills" / "lingonberry-router")
        return ["claude", "-p", prompt, "--max-turns", "4", "--setting-sources", "project",
                "--strict-mcp-config", "--mcp-config", str(cfg),
                "--tools", "Read,Grep,Glob", "--allowedTools", "mcp__lingonberry-router__*"]
    if client == "codex":
        ch = work / "codex-home"; ch.mkdir()
        auth = HOME / ".codex" / "auth.json"
        if auth.exists(): (ch / "auth.json").symlink_to(auth)
        if SKILL:
            shutil.copytree(SKILL_SRC, work / ".agents" / "skills" / "lingonberry-router")
        (ch / "config.toml").write_text(
            'mcp_optional_startup_grace_ms = 5000\n\n'
            '[mcp_servers.lingonberry_router]\n'
            f'command = "{BIN}"\n'
            'args = ["mcp"]\n'
            'default_tools_approval_mode = "approve"\n'
            f'env = {{ LINGONBERRY_HOME = "{LB_HOME}" }}\n'
        )
        env["CODEX_HOME"] = str(ch)
        return ["codex", "exec", "-c", 'approval_policy="never"', "--skip-git-repo-check", "-s", "read-only", "-C", str(work), prompt]
    # The remaining clients are isolated with a throwaway HOME (or XDG dir): real auth/provider
    # files are linked or copied in, but the owner's AGENTS.md, skills and hooks are not.
    def link(src: Path, dst: Path, copy: bool = False):
        dst.parent.mkdir(parents=True, exist_ok=True)
        if not src.exists(): return
        if copy: shutil.copy2(src, dst)
        else: dst.symlink_to(src)
    h = work / "home"; h.mkdir(); env["HOME"] = str(h)
    if SKILL:
        for rel in (".agents/skills", ".config/opencode/skills", ".omp/agent/skills", ".cline/skills", ".claude/skills"):
            shutil.copytree(SKILL_SRC, h / rel / "lingonberry-router")
    lbenv = {"LINGONBERRY_HOME": str(LB_HOME)}
    if client == "opencode":
        cfg_dir = h / ".config" / "opencode"; cfg_dir.mkdir(parents=True, exist_ok=True)
        real = HOME / ".config" / "opencode" / "opencode.json"
        cfg = json.loads(real.read_text()) if real.exists() else {}
        cfg["mcp"] = {"lingonberry-router": {"type": "local", "command": [BIN, "mcp"], "environment": lbenv, "enabled": True}}
        (cfg_dir / "opencode.json").write_text(json.dumps(cfg))
        env["XDG_DATA_HOME"] = str(HOME / ".local" / "share")
        return ["opencode", "run", "-m", MODEL or os.environ.get("ADOPTION_OPENCODE_MODEL", "opencode/big-pickle"), prompt]
    if client == "omp":
        d = h / ".omp" / "agent"
        for n in ("config.yml", "agent.db", "agent.db-wal", "agent.db-shm"): link(HOME / ".omp/agent" / n, d / n, copy=True)
        (d / "mcp.json").write_text(json.dumps(MCP))
        return ["omp", "-p", "--no-session", *(["--model", MODEL] if MODEL else []), prompt]
    if client == "pi":
        d = h / ".pi" / "agent"
        for n in ("auth.json", "models.json", "models-store.json", "settings.json"): link(HOME / ".pi/agent" / n, d / n)
        (d / "mcp.json").write_text(json.dumps(MCP))
        return ["pi", "-p", "--no-session", "--model", MODEL or os.environ.get("ADOPTION_PI_MODEL", "nim/nvidia/nemotron-3-ultra-550b-a55b"), prompt]
    if client == "cline":
        d = h / ".cline" / "data" / "settings"
        for n in ("providers.json", "global-settings.json"): link(HOME / ".cline/data/settings" / n, d / n, copy=True)
        (d / "cline_mcp_settings.json").write_text(json.dumps({"mcpServers": {"lingonberry-router": {
            "transport": {"type": "stdio", "command": BIN, "args": ["mcp"], "env": lbenv}}}}))
        return ["cline", "-y", "--cwd", str(work), prompt]
    raise SystemExit(f"unknown client {client}")


def start_router() -> subprocess.Popen:
    import socket, urllib.request
    src = HOME / ".lingonberry" / "config.json"
    cfg = json.loads(src.read_text()) if src.exists() else {}
    with socket.socket() as sk:
        sk.bind(("127.0.0.1", 0)); port = sk.getsockname()[1]
    cfg["port"] = port
    (LB_HOME / "config.json").write_text(json.dumps(cfg))
    env = dict(os.environ, LINGONBERRY_HOME=str(LB_HOME))
    proc = subprocess.Popen([BIN, "serve", f"127.0.0.1:{port}"], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    for _ in range(60):
        try:
            urllib.request.urlopen(f"http://127.0.0.1:{port}/health", timeout=1); break
        except Exception:
            time.sleep(0.5)
    return proc


def new_calls(offset: int) -> list[dict]:
    if not LOG.exists(): return []
    with LOG.open() as f:
        f.seek(offset); rows = []
        for line in f:
            try: rows.append(json.loads(line))
            except Exception: pass
    return rows


def run_case(client: str, case: dict) -> dict:
    work = Path(tempfile.mkdtemp(prefix="lb-adopt-"))
    env = dict(os.environ)
    offset = LOG.stat().st_size if LOG.exists() else 0
    t0 = time.time(); status = "ok"
    try:
        subprocess.run(cmd_for(client, case["q"], work, env), cwd=work, env=env, capture_output=True,
                       text=True, timeout=TIMEOUT, stdin=subprocess.DEVNULL)
    except subprocess.TimeoutExpired: status = "timeout"
    except Exception as e: status = f"error:{e}"
    calls = [c for c in new_calls(offset) if str(c.get("tool", "")).startswith("lb_")]
    shutil.rmtree(work, ignore_errors=True)
    return {"id": case["id"], "should": case["should_trigger"], "triggered": bool(calls),
            "tools": sorted({c["tool"] for c in calls}), "clients": sorted({c.get("client", "") for c in calls}),
            "status": status, "s": round(time.time() - t0, 1)}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--client", required=True); ap.add_argument("--split", default="val")
    ap.add_argument("--prompt", default=""); ap.add_argument("--skill", action="store_true"); ap.add_argument("--realistic", action="store_true"); ap.add_argument("--model", default=""); ap.add_argument("--runs", type=int, default=1); ap.add_argument("--limit", type=int, default=0)
    a = ap.parse_args()
    global MODEL, SKILL, REALISTIC, LOG
    MODEL = a.model; SKILL = a.skill; REALISTIC = a.realistic
    if REALISTIC: LOG = HOME / ".lingonberry" / "logs" / "mcp-calls.jsonl"
    cases = [c for c in json.load(open(ROOT / "adoption_cases.json")) if a.split in ("all", c["split"])]
    if a.prompt: cases = [{"id": "wiring", "q": a.prompt, "should_trigger": True, "split": "all"}]  # forced call: proves registration only
    if a.limit: cases = cases[:a.limit]
    rows = []
    router = None if REALISTIC else start_router()
    for c in cases:
        runs = [run_case(a.client, c) for _ in range(a.runs)]
        rate = sum(r["triggered"] for r in runs) / len(runs)
        rows.append({"id": c["id"], "should": c["should_trigger"], "rate": rate, "runs": runs})
        print(f'{c["id"]} should={c["should_trigger"]!s:5} rate={rate:.2f} {runs[0]["tools"]} {runs[0]["status"]} {runs[0]["s"]}s', flush=True)
    if router: router.terminate()
    pos = [r for r in rows if r["should"]]; neg = [r for r in rows if not r["should"]]
    tp = sum(r["rate"] > 0.5 for r in pos) / max(len(pos), 1); fp = sum(r["rate"] > 0.5 for r in neg) / max(len(neg), 1)
    out = ROOT / "results"; out.mkdir(exist_ok=True)
    (out / f"adoption-{a.client}{'-realistic' if a.realistic else ''}{'-skill' if a.skill else ''}{'-' + a.model.replace('/', '_').replace(':', '_') if a.model else ''}-{time.strftime('%Y%m%d-%H%M%S')}.json").write_text(json.dumps(rows, indent=1))
    print(f"client={a.client} split={a.split} should-trigger={tp:.2f} false-trigger={fp:.2f} (gate: >=0.80, <=0.10)")
    return 0 if tp >= 0.8 and fp <= 0.1 else 1


if __name__ == "__main__":
    sys.exit(main())
