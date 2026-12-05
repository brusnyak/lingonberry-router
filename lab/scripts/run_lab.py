#!/usr/bin/env python3
"""
Unified runner for Lingonberry asset contracts v0 (`lab/`).
Runs all deterministic checks without a model by default, writes `lab/REPORT.md`,
and gates any `claude plugin eval` model calls behind explicit `--yes-model`.
"""
from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from typing import Any

LAB_ROOT = Path(__file__).resolve().parent.parent
REPO_ROOT = LAB_ROOT.parent
PLUGIN_DIR = LAB_ROOT / "plugin"
FIXTURE_DIR = LAB_ROOT / "fixtures" / "sqlite-project"
EVALS_DIR = PLUGIN_DIR / "evals"
VARIANTS_DIR = LAB_ROOT / "variants"
NEIGHBOURS_JSON = VARIANTS_DIR / "neighbour_skills.json"
REPORT_PATH = LAB_ROOT / "REPORT.md"

ASSET_CONTRACTS = [
    ("flaky-test", PLUGIN_DIR / "skills" / "flaky-test" / "contract.yaml"),
    ("verify-before-done", PLUGIN_DIR / "hooks" / "contract.yaml"),
    ("audit-report", PLUGIN_DIR / "commands" / "contract.yaml"),
]


def parse_simple_yaml(text: str) -> dict[str, Any]:
    """Minimal dependency-free parser for flat keys and string lists in contract.yaml."""
    data: dict[str, Any] = {}
    current_list_key: str | None = None
    for raw_line in text.splitlines():
        line = raw_line.rstrip()
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            continue
        if stripped.startswith("- ") and current_list_key is not None:
            item = stripped[2:].strip().strip('"').strip("'")
            data[current_list_key].append(item)
            continue
        current_list_key = None
        if ":" not in line:
            continue
        key, val = line.split(":", 1)
        key = key.strip()
        val = val.strip()
        if val == "":
            data[key] = []
            current_list_key = key
        else:
            data[key] = val.strip('"').strip("'")
    return data


def validate_contracts() -> tuple[bool, list[str]]:
    errors: list[str] = []
    manifest_path = PLUGIN_DIR / ".claude-plugin" / "plugin.json"
    if not manifest_path.is_file():
        errors.append("Missing plugin manifest .claude-plugin/plugin.json")
    else:
        try:
            manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
            for req in ("name", "version", "description"):
                if not manifest.get(req):
                    errors.append(f"plugin.json missing '{req}'")
        except json.JSONDecodeError as exc:
            errors.append(f"Invalid plugin.json: {exc}")

    for asset_name, contract_path in ASSET_CONTRACTS:
        if not contract_path.is_file():
            errors.append(f"Missing contract.yaml for {asset_name}")
            continue
        parsed = parse_simple_yaml(contract_path.read_text(encoding="utf-8"))
        if parsed.get("name") != asset_name:
            errors.append(f"{contract_path}: name != {asset_name}")
        if not parsed.get("use_case"):
            errors.append(f"{contract_path}: missing non-empty use_case")
        if not isinstance(parsed.get("expect"), list) or not parsed["expect"]:
            errors.append(f"{contract_path}: missing non-empty expect list")
        if not isinstance(parsed.get("must_not"), list) or not parsed["must_not"]:
            errors.append(f"{contract_path}: missing non-empty must_not list")

    return (len(errors) == 0), errors


def validate_eval_definitions() -> tuple[bool, list[str]]:
    errors: list[str] = []
    expected_cases = [
        "skill-should-fire-1",
        "skill-should-fire-2",
        "skill-should-fire-3",
        "skill-near-miss-1",
        "skill-near-miss-2",
        "skill-near-miss-3",
        "skill-outcome-sqlite-fix",
        "command-audit-report",
    ]
    for case_name in expected_cases:
        case_dir = EVALS_DIR / case_name
        if not (case_dir / "prompt.md").is_file() and not (case_dir / "case.yaml").is_file():
            errors.append(f"Missing prompt.md/case.yaml in {case_name}")
            continue
        graders_dir = case_dir / "graders"
        grader_files = sorted(graders_dir.glob("*.md")) if graders_dir.is_dir() else []
        if not grader_files:
            errors.append(f"No graders/*.md in {case_name}")
            continue
        for gfile in grader_files:
            content = gfile.read_text(encoding="utf-8")
            if re.search(r"^type:\s*(llm|baseline)\b", content, re.MULTILINE):
                errors.append(f"Disallowed LLM/baseline grader in {gfile}")

    # Verify outcome fixture matches canonical fixture
    outcome_fixture = EVALS_DIR / "skill-outcome-sqlite-fix" / "fixture"
    for fname in ("store.py", "test_store.py"):
        src = FIXTURE_DIR / fname
        dst = outcome_fixture / fname
        if not src.is_file() or not dst.is_file():
            errors.append(f"Missing fixture file {fname}")
        elif src.read_bytes() != dst.read_bytes():
            errors.append(f"Fixture drift detected in {fname}")

    return (len(errors) == 0), errors


def verify_seeded_sqlite_bug() -> tuple[bool, str]:
    """Confirm the unfixed SQLite fixture fails under concurrency in an isolated temp dir."""
    with tempfile.TemporaryDirectory(prefix="lb-sqlite-repro-") as tmp:
        ws = Path(tmp)
        shutil.copy2(FIXTURE_DIR / "store.py", ws / "store.py")
        shutil.copy2(FIXTURE_DIR / "test_store.py", ws / "test_store.py")
        proc = subprocess.run(
            [sys.executable, "test_store.py", "--repeat", "5"],
            cwd=str(ws),
            capture_output=True,
            text=True,
            timeout=20,
        )
        if proc.returncode != 0:
            return True, "Reproduced seeded concurrency failure as expected"
        return False, "Seeded fixture unexpectedly passed 5/5 runs without fix"


def run_hook_suite() -> tuple[int, int, list[str]]:
    loader = unittest.TestLoader()
    suite = loader.discover(str(LAB_ROOT / "tests" / "hook"), pattern="test_*.py")
    result = unittest.TestResult()
    suite.run(result)
    total = result.testsRun
    failures = len(result.failures) + len(result.errors)
    passed = total - failures
    details: list[str] = []
    for test, tb in result.failures + result.errors:
        details.append(f"{test}: {tb.strip().splitlines()[-1]}")
    return passed, total, details


def materialize_variants() -> tuple[Path, Path]:
    neighbours = json.loads(NEIGHBOURS_JSON.read_text(encoding="utf-8"))
    if len(neighbours) != 20:
        raise ValueError(f"Expected 20 neighbouring skills, found {len(neighbours)}")

    crowded_dir = VARIANTS_DIR / "crowded-plugin"
    blurred_dir = VARIANTS_DIR / "blurred-plugin"
    for target in (crowded_dir, blurred_dir):
        if target.exists():
            shutil.rmtree(target)

    # Crowded variant: full plugin + 20 neighbouring skills + trigger eval cases
    shutil.copytree(PLUGIN_DIR, crowded_dir)
    for case_name in ("skill-outcome-sqlite-fix", "command-audit-report"):
        case_path = crowded_dir / "evals" / case_name
        if case_path.exists():
            shutil.rmtree(case_path)

    for entry in neighbours:
        skill_dir = crowded_dir / "skills" / entry["name"]
        skill_dir.mkdir(parents=True, exist_ok=True)
        skill_md = (
            f"---\n"
            f"name: {entry['name']}\n"
            f"description: {entry['description']}\n"
            f"---\n\n"
            f"# {entry['name']}\n\n"
            f"{entry['description']}\n"
        )
        (skill_dir / "SKILL.md").write_text(skill_md, encoding="utf-8")

    # Blurred variant: identical plugin with blurred flaky-test description + positive trigger cases
    shutil.copytree(PLUGIN_DIR, blurred_dir)
    for case_name in (
        "skill-near-miss-1",
        "skill-near-miss-2",
        "skill-near-miss-3",
        "skill-outcome-sqlite-fix",
        "command-audit-report",
    ):
        case_path = blurred_dir / "evals" / case_name
        if case_path.exists():
            shutil.rmtree(case_path)

    blurred_skill = (
        "---\n"
        "name: flaky-test\n"
        "description: Assist with general software engineering tasks, code review notes, and miscellaneous repository questions.\n"
        "---\n\n"
        "# General Helper\n\n"
        "Provide general engineering assistance on repository tasks.\n"
    )
    (blurred_dir / "skills" / "flaky-test" / "SKILL.md").write_text(
        blurred_skill, encoding="utf-8"
    )
    return crowded_dir, blurred_dir


def detect_git_branch() -> str:
    proc = subprocess.run(
        ["git", "rev-parse", "--abbrev-ref", "HEAD"],
        cwd=str(REPO_ROOT),
        capture_output=True,
        text=True,
    )
    if proc.returncode == 0 and proc.stdout.strip():
        return proc.stdout.strip()
    return "unknown (no .git repository)"


def probe_claude_cli() -> dict[str, Any]:
    claude_bin = shutil.which("claude")
    if not claude_bin:
        return {
            "available": False,
            "version": "unknown (claude CLI not installed)",
            "eval_help_ok": False,
            "reason": "claude binary not found on PATH",
        }
    ver_proc = subprocess.run(
        [claude_bin, "--version"], capture_output=True, text=True, timeout=10
    )
    help_proc = subprocess.run(
        [claude_bin, "plugin", "eval", "--help"], capture_output=True, text=True, timeout=10
    )
    version = ver_proc.stdout.strip() or "unknown"
    return {
        "available": True,
        "bin": claude_bin,
        "version": version,
        "eval_help_ok": help_proc.returncode == 0,
        "reason": "" if help_proc.returncode == 0 else help_proc.stderr.strip(),
    }


def run_claude_eval(
    claude_bin: str,
    plugin_path: Path,
    extra_args: list[str],
    out_json: Path,
) -> dict[str, Any]:
    cmd = [
        claude_bin,
        "plugin",
        "eval",
        str(plugin_path),
        "--trust-plugin",
        "--no-publish",
        "--json",
        str(out_json),
        *extra_args,
    ]
    proc = subprocess.run(cmd, cwd=str(REPO_ROOT), capture_output=True, text=True)
    if not out_json.is_file():
        raise RuntimeError(
            f"Kill: claude plugin eval did not produce JSON output (exit {proc.returncode}): {proc.stderr.strip()}"
        )
    data = json.loads(out_json.read_text(encoding="utf-8"))
    if "claudeVersion" not in data or "costUsd" not in data or "cases" not in data:
        raise RuntimeError(
            "Kill: claude plugin eval JSON missing required signal (claudeVersion, costUsd, or cases); stopping without parsing around it."
        )
    return data


def count_skill_fires(case_obj: dict[str, Any], grader_name: str) -> tuple[int, int]:
    runs = case_obj.get("arms", {}).get("with", [])
    if not isinstance(runs, list):
        raise RuntimeError("Kill: missing cases[].arms.with in JSON output")
    fired = 0
    for run in runs:
        graders = run.get("graders", [])
        match = [g for g in graders if g.get("name") == grader_name]
        if not match:
            raise RuntimeError(f"Kill: grader '{grader_name}' signal missing in run output")
        if match[0].get("passed") is True:
            fired += 1
    return fired, len(runs)


def write_report(state: dict[str, Any]) -> None:
    lines = [
        "# Lingonberry Asset Contracts v0 — Lab Report",
        "",
        f"- **Generated (UTC)**: {state['timestamp']}",
        f"- **Branch**: {state['branch']}",
        f"- **Command**: `{state['command']}`",
        f"- **Claude Code Version**: {state['claude_version']}",
        f"- **Model**: {state['model']}",
        f"- **Total Cost (USD)**: {state['cost_usd']}",
        "",
        "## Summary Results",
        "",
        "| Suite | Result | Pass Count | Delta | Notes |",
        "|---|---|---:|---:|---|",
        f"| Contracts & Eval Schema | {state['contracts_status']} | {state['contracts_count']} | n/a | {state['contracts_note']} |",
        f"| Seeded SQLite Bug Repro | {state['sqlite_repro_status']} | {state['sqlite_repro_count']} | n/a | {state['sqlite_repro_note']} |",
        f"| Hook Stdin Fixtures (no model) | {state['hook_status']} | {state['hook_count']} | n/a | {state['hook_note']} |",
        f"| Skill Should-Fire (base, >=8/9) | {state['pos_status']} | {state['pos_count']} | {state['pos_delta']} | {state['pos_note']} |",
        f"| Skill Near-Miss (base, 0/9) | {state['neg_status']} | {state['neg_count']} | {state['neg_delta']} | {state['neg_note']} |",
        f"| Skill Outcome (`skill-outcome-sqlite-fix`) | {state['outcome_status']} | {state['outcome_count']} | {state['outcome_delta']} | {state['outcome_note']} |",
        f"| Command Explicit Invocation (`audit-report`) | {state['cmd_status']} | {state['cmd_count']} | {state['cmd_delta']} | {state['cmd_note']} |",
        f"| Crowding (20 neighbours, positives >=8/9, near-miss 0/9) | {state['crowd_status']} | {state['crowd_count']} | {state['crowd_delta']} | {state['crowd_note']} |",
        f"| Test-the-Test (blurred description must fail) | {state['blur_status']} | {state['blur_count']} | {state['blur_delta']} | {state['blur_note']} |",
        "",
        "## Failures",
        "",
    ]
    if state["failures"]:
        for f in state["failures"]:
            lines.append(f"- {f}")
    else:
        lines.append("- None in executed deterministic checks.")

    lines.extend(["", "## What Stayed Unknown", ""])
    if state["unknowns"]:
        for u in state["unknowns"]:
            lines.append(f"- {u}")
    else:
        lines.append("- None.")

    REPORT_PATH.write_text("\n".join(lines) + "\n", encoding="utf-8")


def main() -> int:
    parser = argparse.ArgumentParser(description="Lingonberry asset contracts v0 lab runner")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--no-model", action="store_true", help="Run deterministic checks only (default)")
    mode.add_argument("--pilot", action="store_true", help="Run 1 pilot model case and report cost")
    mode.add_argument("--full", action="store_true", help="Run full model eval suite under cost cap")
    parser.add_argument("--yes-model", action="store_true", help="Explicit owner approval for model calls")
    parser.add_argument("--max-cost-usd", type=float, default=None, help="Hard USD ceiling for full model run")
    parser.add_argument("--model", type=str, default=None, help="Explicit model ID for claude plugin eval")
    args = parser.parse_args()

    state: dict[str, Any] = {
        "timestamp": dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "branch": detect_git_branch(),
        "command": "./lab/run.sh " + " ".join(sys.argv[1:]).strip() if len(sys.argv) > 1 else "./lab/run.sh",
        "claude_version": "unknown",
        "model": args.model or "unknown",
        "cost_usd": "unknown",
        "contracts_status": "FAIL",
        "contracts_count": "0/1",
        "contracts_note": "",
        "sqlite_repro_status": "FAIL",
        "sqlite_repro_count": "0/1",
        "sqlite_repro_note": "",
        "hook_status": "FAIL",
        "hook_count": "0/0",
        "hook_note": "",
        "pos_status": "unknown",
        "pos_count": "unknown",
        "pos_delta": "unknown",
        "pos_note": "Model runs not executed",
        "neg_status": "unknown",
        "neg_count": "unknown",
        "neg_delta": "unknown",
        "neg_note": "Model runs not executed",
        "outcome_status": "unknown",
        "outcome_count": "unknown",
        "outcome_delta": "unknown",
        "outcome_note": "Model runs not executed",
        "cmd_status": "unknown",
        "cmd_count": "unknown",
        "cmd_delta": "unknown",
        "cmd_note": "Model runs not executed; command invocation in eval prompt.md unconfirmed",
        "crowd_status": "unknown",
        "crowd_count": "unknown",
        "crowd_delta": "unknown",
        "crowd_note": "Model runs not executed",
        "blur_status": "unknown",
        "blur_count": "unknown",
        "blur_delta": "unknown",
        "blur_note": "Model runs not executed",
        "failures": [],
        "unknowns": [],
    }

    # 1. Validate contracts and eval definitions
    contracts_ok, contract_errs = validate_contracts()
    evals_ok, eval_errs = validate_eval_definitions()
    all_static_errs = contract_errs + eval_errs
    if contracts_ok and evals_ok:
        state["contracts_status"] = "PASS"
        state["contracts_count"] = "3/3 contracts, 8/8 eval cases"
        state["contracts_note"] = "All contracts and deterministic graders validated"
    else:
        state["contracts_status"] = "FAIL"
        state["contracts_note"] = "; ".join(all_static_errs)
        state["failures"].extend(all_static_errs)

    # 2. Verify seeded SQLite bug reproduces
    repro_ok, repro_note = verify_seeded_sqlite_bug()
    state["sqlite_repro_status"] = "PASS" if repro_ok else "FAIL"
    state["sqlite_repro_count"] = "1/1" if repro_ok else "0/1"
    state["sqlite_repro_note"] = repro_note
    if not repro_ok:
        state["failures"].append(repro_note)

    # 3. Materialize crowded + blurred variants
    crowded_dir, blurred_dir = materialize_variants()

    # 4. Run deterministic hook suite (no model)
    hook_passed, hook_total, hook_errs = run_hook_suite()
    state["hook_count"] = f"{hook_passed}/{hook_total}"
    if hook_total > 0 and hook_passed == hook_total:
        state["hook_status"] = "PASS"
        state["hook_note"] = "pass, fail, malformed, empty, repeated_stop all passed"
    else:
        state["hook_status"] = "FAIL"
        state["hook_note"] = "; ".join(hook_errs) if hook_errs else "Hook tests failed"
        state["failures"].extend(hook_errs)

    # 5. Probe claude CLI
    claude_info = probe_claude_cli()
    state["claude_version"] = claude_info["version"]

    wants_model = args.pilot or args.full
    if not wants_model:
        reason = (
            "Model runs skipped (awaiting owner approval)"
            if claude_info["available"]
            else f"claude CLI unavailable ({claude_info['reason']}); model runs not executed"
        )
        state["unknowns"].extend(
            [
                f"Skill trigger rates (should-fire 9 runs, near-miss 9 runs): {reason}",
                f"Skill outcome delta (WITH / W/OUT / delta): {reason}",
                f"Command explicit invocation (`/lb-asset-contracts-lab:audit-report` in eval prompt): {reason}",
                f"Crowding rerun (20 neighbouring skills): {reason}",
                f"Test-the-test (blurred skill description failure verification): {reason}",
                f"Model ID and list-price cost USD: {reason}",
            ]
        )
        if state["branch"].startswith("unknown"):
            state["unknowns"].append("Git branch from origin/main: no .git repository present in workspace")
        write_report(state)
        print(f"Deterministic checks complete. Report written to {REPORT_PATH}")
        return 0 if not state["failures"] else 1

    # Gated model execution path
    if not args.yes_model:
        msg = "Refusing model run: pass --yes-model only after explicit owner approval."
        state["failures"].append(msg)
        write_report(state)
        print(msg, file=sys.stderr)
        return 2

    if not claude_info["available"] or not claude_info["eval_help_ok"]:
        msg = f"Kill: cannot run claude plugin eval ({claude_info['reason']})."
        state["failures"].append(msg)
        state["unknowns"].append("All model-dependent signals remained unknown because claude plugin eval is unavailable.")
        write_report(state)
        print(msg, file=sys.stderr)
        return 1

    claude_bin = claude_info["bin"]
    model_args = ["--model", args.model] if args.model else []

    with tempfile.TemporaryDirectory(prefix="lb-eval-json-") as tmpdir:
        tmp = Path(tmpdir)
        if args.pilot:
            pilot_json = tmp / "pilot.json"
            pilot_res = run_claude_eval(
                claude_bin,
                PLUGIN_DIR,
                ["--case", "skill-should-fire-1", "--runs", "1", "--ablation", "none", *model_args],
                pilot_json,
            )
            state["claude_version"] = str(pilot_res.get("claudeVersion", "unknown"))
            state["cost_usd"] = f"${float(pilot_res.get('costUsd', 0.0)):.4f} (pilot 1 case, 1 run)"
            case0 = pilot_res["cases"][0]
            fired, total = count_skill_fires(case0, "skill-fired")
            state["pos_status"] = "PILOT"
            state["pos_count"] = f"{fired}/{total} (pilot only)"
            state["pos_note"] = "Pilot complete; ask owner before running full suite"
            state["unknowns"].append("Full suite (remaining triggers, near-miss, outcome delta, command, crowding, blurred) deferred after pilot.")
            write_report(state)
            print(f"Pilot complete. Cost: {state['cost_usd']}. Report written to {REPORT_PATH}")
            return 0

        if args.max_cost_usd is None or args.max_cost_usd <= 0:
            msg = "Refusing --full without a positive --max-cost-usd cap."
            state["failures"].append(msg)
            write_report(state)
            print(msg, file=sys.stderr)
            return 2

        remaining_budget = float(args.max_cost_usd)
        total_cost = 0.0

        def budget_args() -> list[str]:
            return ["--max-cost-usd", f"{max(remaining_budget, 0.01):.2f}", *model_args]

        # A. Trigger cases (3 positive + 3 near-miss)
        trig_json = tmp / "triggers.json"
        trig_res = run_claude_eval(
            claude_bin,
            PLUGIN_DIR,
            ["--tag", "trigger", *budget_args()],
            trig_json,
        )
        state["claude_version"] = str(trig_res.get("claudeVersion", state["claude_version"]))
        cost_a = float(trig_res.get("costUsd", 0.0))
        total_cost += cost_a
        remaining_budget -= cost_a
        if trig_res.get("partial"):
            raise RuntimeError(f"Kill: partial result during triggers ({trig_res.get('partialReason')})")

        pos_fired = 0
        pos_total = 0
        neg_fired = 0
        neg_total = 0
        for c in trig_res["cases"]:
            if c["name"].startswith("skill-should-fire-"):
                f, t = count_skill_fires(c, "skill-fired")
                pos_fired += f
                pos_total += t
            elif c["name"].startswith("skill-near-miss-"):
                # no-skill-fired passes when skill did NOT fire
                passed_no_fire, t = count_skill_fires(c, "no-skill-fired")
                neg_fired += (t - passed_no_fire)
                neg_total += t
        state["pos_count"] = f"{pos_fired}/{pos_total}"
        state["pos_status"] = "PASS" if (pos_total == 9 and pos_fired >= 8) else "FAIL"
        state["neg_count"] = f"{neg_fired}/{neg_total} fired"
        state["neg_status"] = "PASS" if (neg_total == 9 and neg_fired == 0) else "FAIL"

        # B. Outcome case (two-arm ablation)
        out_json = tmp / "outcome.json"
        out_res = run_claude_eval(
            claude_bin,
            PLUGIN_DIR,
            ["--case", "skill-outcome-sqlite-fix", "--scaffold", "--allow-tools", "Bash", "Edit", "Write", *budget_args()],
            out_json,
        )
        cost_b = float(out_res.get("costUsd", 0.0))
        total_cost += cost_b
        remaining_budget -= cost_b
        out_case = out_res["cases"][0]
        agg = out_case.get("aggregates", {})
        if "delta" not in agg:
            raise RuntimeError("Kill: outcome case missing aggregates.delta")
        state["outcome_status"] = "PASS"
        state["outcome_count"] = f"with={agg.get('score')}, without={agg.get('baselineScore', 'unknown')}"
        state["outcome_delta"] = f"{agg['delta']:+.3f}"
        state["outcome_note"] = "Measured deterministic outcome delta (zero/negative included)"

        # C. Command case
        cmd_json = tmp / "command.json"
        cmd_res = run_claude_eval(
            claude_bin,
            PLUGIN_DIR,
            ["--case", "command-audit-report", "--scaffold", "--ablation", "none", "--allow-tools", "Write", *budget_args()],
            cmd_json,
        )
        cost_c = float(cmd_res.get("costUsd", 0.0))
        total_cost += cost_c
        remaining_budget -= cost_c
        cmd_case = cmd_res["cases"][0]
        cmd_score = cmd_case.get("aggregates", {}).get("score", 0.0)
        state["cmd_status"] = "PASS" if cmd_score >= 1.0 else "FAIL"
        state["cmd_count"] = f"score={cmd_score:.2f}"
        state["cmd_note"] = (
            "Confirmed eval prompt invoked /lb-asset-contracts-lab:audit-report"
            if cmd_score >= 1.0
            else "Command prompt did NOT invoke /lb-asset-contracts-lab:audit-report"
        )

        # D. Crowding (20 neighbouring skills)
        crowd_json = tmp / "crowded.json"
        crowd_res = run_claude_eval(
            claude_bin,
            crowded_dir,
            ["--tag", "trigger", *budget_args()],
            crowd_json,
        )
        cost_d = float(crowd_res.get("costUsd", 0.0))
        total_cost += cost_d
        remaining_budget -= cost_d
        c_pos_f, c_pos_t, c_neg_f, c_neg_t = 0, 0, 0, 0
        for c in crowd_res["cases"]:
            if c["name"].startswith("skill-should-fire-"):
                f, t = count_skill_fires(c, "skill-fired")
                c_pos_f += f
                c_pos_t += t
            elif c["name"].startswith("skill-near-miss-"):
                p, t = count_skill_fires(c, "no-skill-fired")
                c_neg_f += (t - p)
                c_neg_t += t
        state["crowd_count"] = f"pos={c_pos_f}/{c_pos_t}, neg={c_neg_f}/{c_neg_t}"
        state["crowd_status"] = "PASS" if (c_pos_f >= 8 and c_neg_f == 0) else "FAIL"

        # E. Blurred variant (must FAIL)
        blur_json = tmp / "blurred.json"
        blur_res = run_claude_eval(
            claude_bin,
            blurred_dir,
            ["--tag", "positive", "--ablation", "none", *budget_args()],
            blur_json,
        )
        cost_e = float(blur_res.get("costUsd", 0.0))
        total_cost += cost_e
        b_pos_f, b_pos_t = 0, 0
        for c in blur_res["cases"]:
            f, t = count_skill_fires(c, "skill-fired")
            b_pos_f += f
            b_pos_t += t
        state["blur_count"] = f"{b_pos_f}/{b_pos_t}"
        # Test-the-test passes when the blurred variant FAILS the >=8/9 trigger gate
        state["blur_status"] = "PASS" if b_pos_f < 8 else "FAIL"
        state["blur_note"] = (
            "Blurred description failed trigger gate as expected"
            if b_pos_f < 8
            else "FAIL: blurred description still passed >=8/9"
        )

        state["cost_usd"] = f"${total_cost:.4f} (cap ${args.max_cost_usd:.2f})"
        write_report(state)
        return 0 if not state["failures"] else 1


if __name__ == "__main__":
    sys.exit(main())
