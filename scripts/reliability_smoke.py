#!/usr/bin/env python3
"""Real-worker acceptance on synthetic files; never grants paid approval.
Example: python3 scripts/reliability_smoke.py --worker pi:nim --worker codex
Count is per worker and includes the three ordered fanout branches. All must pass.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import secrets
import shlex
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import urllib.request

ACTIVE = {"queued", "leased", "running"}


def command(argv, cwd, **kwargs):
    return subprocess.run(argv, cwd=cwd, check=True, capture_output=True, text=True, **kwargs)


def gate_for(marker):
    code = f"from pathlib import Path; assert Path('fixture.txt').read_text() == {marker + chr(10)!r}"
    return shlex.join([sys.executable, "-c", code])


def verify(run, worker, marker, fixture=None):
    if run.get("worker") != worker or run.get("failover_from"):
        return "worker_mismatch"
    if run.get("state") != "done" or run.get("gate_status") != "passed" or run.get("gate_passed") is not True:
        return "state_or_gate"
    if fixture is not None:
        if run.get("worktree_status") != "applied" or fixture.read_text() != marker + "\n":
            return "base_artifact"
    elif (run.get("output") or "").strip() != marker:
        return "output_mismatch"
    return None


def self_check():
    run = dict(worker="test", state="done", gate_status="passed", gate_passed=True, output="MARK\n")
    assert verify(run, "test", "MARK") is None
    assert verify(run, "test", "OTHER") == "output_mismatch"
    assert verify({**run, "gate_passed": False}, "test", "MARK") == "state_or_gate"
    assert verify({**run, "worker": "other"}, "test", "MARK") == "worker_mismatch"
    with tempfile.TemporaryDirectory() as tmp:
        fixture = Path(tmp) / "fixture.txt"
        fixture.write_text("MARK\n")
        command(["/bin/sh", "-c", gate_for("MARK")], tmp)
        assert verify({**run, "worktree_status": "applied"}, "test", "MARK", fixture) is None
        fixture.write_text("wrong\n")
        assert verify({**run, "worktree_status": "applied"}, "test", "MARK", fixture) == "base_artifact"
    print("self-check PASS (no daemon or provider calls)")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", default="core/target/debug/lingonberry-core")
    parser.add_argument("--worker", action="append", help="Pinned worker ID; repeat for a pool (default pi:nim)")
    parser.add_argument("--model", help="Explicit override, permitted with exactly one worker")
    parser.add_argument("--count", type=int, default=20, help="Tasks per worker, minimum 20")
    parser.add_argument("--timeout-s", type=int, default=60, help="Hard execution cap per run (5..3600)")
    parser.add_argument("--self-check", action="store_true")
    args = parser.parse_args()
    if args.self_check:
        self_check()
        return 0
    workers = list(dict.fromkeys(args.worker or ["pi:nim"]))
    if args.count < 20 or not 5 <= args.timeout_s <= 3600 or (args.model and len(workers) != 1):
        parser.error("count must be >=20, timeout 5..3600, and model requires one worker")
    binary = str(Path(args.binary).resolve())
    home = Path(tempfile.mkdtemp(prefix="lb-reliability-"))
    # Keep one immutable executable for daemon and CLI probes even if another
    # development build replaces the original path during a long live matrix.
    candidate = home / "lingonberry-core"
    shutil.copy2(binary, candidate)
    binary = str(candidate)
    (home / "candidate.json").write_text(json.dumps({
        "sha256": hashlib.sha256(candidate.read_bytes()).hexdigest(),
        "source": str(Path(args.binary).resolve()),
    }))
    repo = home / "fixture-repo"
    repo.mkdir()
    daemon = None
    passed = attempted = skipped = 0
    try:
        source = Path(os.environ.get("LINGONBERRY_HOME", str(Path.home() / ".lingonberry")))
        config = json.loads((source / "config.json").read_text())
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        config.update(port=port, execution="live", paid_keys_require_approval=True, overnight_enabled=False,
                      overnight_budget_usd=0, hermes_auto_propose=False, hermes_auto_apply_passed=False,
                      auto_promote_dag=False, smart_select=False, recall_injection=False, owner_channel_ids=[],
                      user_asset_roots=[], skill_vault_paths=[], prompt_library_paths=[], fnox_profiles=[])
        (home / "config.json").write_text(json.dumps(config))
        (home / "config.json").chmod(0o600)
        env = dict(os.environ, LINGONBERRY_HOME=str(home), LINGONBERRY_NO_TELEMETRY="1")
        marker_read = "READ_" + secrets.token_hex(12)
        (repo / "input.txt").write_text(marker_read + "\n")
        (repo / "fixture.txt").write_text("initial\n")
        for argv in [["git", "init", "-q"], ["git", "add", "."],
                     ["git", "-c", "user.name=Smoke", "-c", "user.email=smoke@invalid", "-c", "core.hooksPath=/dev/null", "commit", "-qm", "fixture"]]:
            command(argv, repo)
        with (home / "daemon.log").open("w") as log:
            daemon = subprocess.Popen([binary, "serve", f"127.0.0.1:{port}"], cwd=repo, env=env, stdout=log, stderr=log)
        base = f"http://127.0.0.1:{port}"

        def request(path, data=None):
            token = (home / "api.token").read_text().strip()
            req = urllib.request.Request(base + path, data=None if data is None else json.dumps(data).encode(),
                                         headers={"Authorization": "Bearer " + token, "Content-Type": "application/json"})
            with urllib.request.urlopen(req, timeout=10) as response:
                return json.load(response)

        def rpc(tool, payload):
            reply = request("/api/mcp", {"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                                         "params": {"name": tool, "arguments": payload}})
            return json.loads(reply["result"]["content"][0]["text"])

        deadline = time.monotonic() + 30
        while True:
            try:
                snapshot = request("/api/snapshot")
                break
            except (OSError, ValueError):
                if daemon.poll() is not None or time.monotonic() >= deadline:
                    raise RuntimeError("daemon_startup")
                time.sleep(0.2)
        discovered = rpc("lb_status", {"action": "discover"})
        for worker in workers:
            found = any(w.get("id") == worker for w in discovered.get("workers", []))
            states = [w.get("status") for w in snapshot.get("workers", [])
                      if w.get("name") == worker or (worker.startswith("pi:") and w.get("provider") == worker[3:])]
            print(json.dumps({"worker": worker, "discovered": found, "statuses": states}), flush=True)
            failures = done = 0
            while done < args.count and failures < 2:
                fanout = done == 3 and failures == 0
                size = 3 if fanout else 1
                kind = "fanout" if fanout else ["read", "literal", "write"][done % 3]
                markers = [(marker_read if kind == "read" else "SMOKE_" + secrets.token_hex(12)) for _ in range(size)]
                prompts = [("Read input.txt and reply with exactly its contents, no explanation." if kind == "read" else
                            f"Edit only fixture.txt to contain exactly {m} followed by one newline." if kind == "write" else
                            f"Reply with exactly {m}, no explanation. Do not read or modify any files.") for m in markers]
                payload = dict(worker=worker, read_only=kind != "write", worktree=kind == "write", live_api=True,
                               execution_timeout_s=args.timeout_s, wait_ms=0, gate=gate_for(markers[0]) if kind == "write" else "true")
                if kind != "literal":
                    payload["cwd"] = str(repo)
                if args.model:
                    payload["model"] = args.model
                started = time.monotonic()
                processed = 0
                try:
                    if kind == "read":  # Exercise the actual CLI submission path as well as native MCP.
                        argv = [binary, "run", prompts[0], "--submit", "--worker", worker, "--read-only", "--live-api", "--gate", "true",
                                "--execution-timeout-s", str(args.timeout_s), "--cwd", str(repo)]
                        if args.model:
                            argv += ["--model", args.model]
                        result = command(argv, repo, env=env, timeout=15)
                        ids = [result.stdout.strip()]
                    else:
                        reply = rpc("lb_fanout" if fanout else "lb_run", {**payload, "prompts" if fanout else "prompt": prompts if fanout else prompts[0]})
                        ids = [r["id"] for r in reply["runs"]] if fanout else [reply["run"]["id"]]
                    if len(ids) != size or len(set(ids)) != size:
                        raise RuntimeError("fanout_count_or_duplicate")
                    for i, run_id in enumerate(ids):
                        while True:
                            run = request("/api/runs/" + run_id)
                            if run.get("state") not in ACTIVE:
                                break
                            if time.monotonic() - started > args.timeout_s + 40:
                                raise RuntimeError("poll_timeout")
                            time.sleep(0.25)
                        (home / (run_id + ".json")).write_text(json.dumps(run))
                        error = verify(run, worker, markers[i], repo / "fixture.txt" if kind == "write" else None)
                        if error is None and kind == "write":
                            command(["git", "add", "fixture.txt"], repo)
                            command(["git", "-c", "user.name=Smoke", "-c", "user.email=smoke@invalid", "-c", "core.hooksPath=/dev/null", "commit", "-qm", "verified write"], repo)
                        passed += error is None
                        failures += error is not None
                        processed += 1
                        print(json.dumps({"worker": worker, "kind": kind, "branch": i, "id": run_id, "pass": error is None, "failure": error}), flush=True)
                except Exception as exc:
                    # No retry: a lost response may already have admitted the task.
                    failures += size - processed
                    with (home / "errors.log").open("a") as log:
                        log.write(f"{worker} {kind}: {type(exc).__name__}\n")
                        if isinstance(exc, subprocess.CalledProcessError):
                            log.write((exc.stdout or "") + (exc.stderr or ""))
                    print(json.dumps({"worker": worker, "kind": kind, "pass": False, "failure": type(exc).__name__}), flush=True)
                attempted += size
                done += size
            skipped += args.count - done
        ok = passed == len(workers) * args.count and skipped == 0
        print(json.dumps({"passed": passed, "attempted": attempted, "skipped": skipped, "planned": len(workers) * args.count, "gate": "PASS" if ok else "FAIL"}))
        return 0 if ok else 1
    except Exception as exc:
        print(json.dumps({"gate": "FAIL", "failure": type(exc).__name__}))
        return 1
    finally:
        if daemon is not None:
            daemon.terminate()
            try:
                daemon.wait(timeout=10)
            except subprocess.TimeoutExpired:
                daemon.kill()
                daemon.wait(timeout=10)
        print(f"Artifacts preserved: {home}")


if __name__ == "__main__":
    raise SystemExit(main())
