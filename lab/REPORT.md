# Lingonberry Asset Contracts v0 — Lab Report

- **Generated (UTC)**: 2026-12-04T20:17:12Z
- **Branch**: unknown (no .git repository)
- **Command**: `./lab/run.sh`
- **Claude Code Version**: unknown (claude CLI not installed)
- **Model**: unknown
- **Total Cost (USD)**: unknown

## Summary Results

| Suite | Result | Pass Count | Delta | Notes |
|---|---|---:|---:|---|
| Contracts & Eval Schema | PASS | 3/3 contracts, 8/8 eval cases | n/a | All contracts and deterministic graders validated |
| Seeded SQLite Bug Repro | PASS | 1/1 | n/a | Reproduced seeded concurrency failure as expected |
| Hook Stdin Fixtures (no model) | PASS | 5/5 | n/a | pass, fail, malformed, empty, repeated_stop all passed |
| Skill Should-Fire (base, >=8/9) | unknown | unknown | unknown | Model runs not executed |
| Skill Near-Miss (base, 0/9) | unknown | unknown | unknown | Model runs not executed |
| Skill Outcome (`skill-outcome-sqlite-fix`) | unknown | unknown | unknown | Model runs not executed |
| Command Explicit Invocation (`audit-report`) | unknown | unknown | unknown | Model runs not executed; command invocation in eval prompt.md unconfirmed |
| Crowding (20 neighbours, positives >=8/9, near-miss 0/9) | unknown | unknown | unknown | Model runs not executed |
| Test-the-Test (blurred description must fail) | unknown | unknown | unknown | Model runs not executed |

## Failures

- None in executed deterministic checks.

## What Stayed Unknown

- Skill trigger rates (should-fire 9 runs, near-miss 9 runs): claude CLI unavailable (claude binary not found on PATH); model runs not executed
- Skill outcome delta (WITH / W/OUT / delta): claude CLI unavailable (claude binary not found on PATH); model runs not executed
- Command explicit invocation (`/lb-asset-contracts-lab:audit-report` in eval prompt): claude CLI unavailable (claude binary not found on PATH); model runs not executed
- Crowding rerun (20 neighbouring skills): claude CLI unavailable (claude binary not found on PATH); model runs not executed
- Test-the-test (blurred skill description failure verification): claude CLI unavailable (claude binary not found on PATH); model runs not executed
- Model ID and list-price cost USD: claude CLI unavailable (claude binary not found on PATH); model runs not executed
- Git branch from origin/main: no .git repository present in workspace
