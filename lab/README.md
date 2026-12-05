# Lingonberry Asset Contracts v0 (`lab/`)

Isolated evaluation harness for three Claude Code plugin assets and their `contract.yaml` specifications:

1. `plugin/skills/flaky-test/`: `SKILL.md` + `contract.yaml` — diagnoses and fixes a seeded flaky SQLite concurrency test.
2. `plugin/hooks/`: `hooks.json` + `verify-before-done.py` + `contract.yaml` — `Stop` hook gating completion unless the fixture test passes.
3. `plugin/commands/`: `audit-report.md` + `contract.yaml` — read-only command writing `audit-report.md`.

## Running

```bash
# Deterministic checks only (contracts, SQLite bug repro, hook stdin fixtures, variant generation):
./lab/run.sh

# Pilot model check (1 case, 1 run — only after owner approval):
./lab/run.sh --pilot --yes-model

# Full model eval suite (only after pilot cost review & owner cap approval):
./lab/run.sh --full --yes-model --max-cost-usd <cap>
```

Output is written to `lab/REPORT.md`. Any unobserved signal is recorded as `unknown`.
