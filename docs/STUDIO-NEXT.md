# Studio handoff: make Lingonberry Router great (7 Dec 2026)

Read [VISION.md](./VISION.md), then "Build plan v3" in [DELIVERY.md](./DELIVERY.md).
VISION wins on direction; this file wins on order of work.

## Starting point
Start from `main` (the 6 Dec work is merged, PR #17).
Two CI/local tests have failed once and passed on rerun: `apply_never_hangs` (macOS)
and `restart_reaps_orphaned_worker_but_leaves_supervised_one`. Treat both as flaky bugs.

## Parent objective: GitHub issue #16
Issue #16 (task compiler, dry-run `lb_plan`) is the spec: its scope, safety rules,
phases and acceptance criteria apply. This file adds the local state it does not know.

- #16 audits `main` at `0c80730`. Re-audit current `main`:
  the 6 Dec work changed `agents.rs`, `mcp.rs`, `library.rs`, `storage.rs` and others.
- Start with Phase 0 (design note), then one PR per phase.
- #16 forbids dispatch from plans. Existing `lb_run` and `lb_fanout` stay as they are.

## Goal
At the right moment, an agent gets the right skill, command, hook, loop or worker,
uses it, and the result is proven. Today it mostly suggests and is ignored.

## Baseline (recorded 6 Dec in DELIVERY.md, not re-run on 7 Dec)
| Area | Result |
|---|---|
| Adoption telemetry | 499 suggested, 1 read |
| Selection, real catalog | 17/18 tuned, 5/10 unseen paraphrases |
| Adoption passing | Claude Code 5/5, opencode 5/5 (validation) |
| Adoption failing | omp 0/5 (1/5 with skill), Codex 0/5, pi and cline unfinished |
| Runs | 546; 500 on `pi:nim`; test prompts counted as real sessions |

## Gaps from local evidence, mapped onto #16
A plan nobody reads is worthless: 1 and 2 feed Phase 2, and 3 must pass before
Phase 5's comparative benchmark means anything.

1. **Selection that generalises.** Build 60+ real prompts split train/validation/holdout.
   No more hand-written aliases per case. Gate: holdout top-3 >= 80%, false hits <= 10%.
2. **Suggestions get used.** Find why 499 suggestions led to 1 read. First check that
   reads are actually recorded. Shorten answers, give the reason, abstain when unsure.
   Gate: reads or follows measured per client, before and after.
3. **Failing clients.** Codex: trace MCP startup with `RUST_LOG` (approval gating,
   annotations and server name are already ruled out). Then omp, pi, cline.
   Gate: should-trigger >= 80%, false calls <= 10%.
4. **Delegation.** Classify the main errors (approval refusals, stalls, empty output).
   Keep test runs out of session counts. Gate: five real gated tasks pass.
5. **Clean install.** Clean Linux container and macOS: install, then `doctor` green.

No core-set curation, new UI views or site work under this handoff.

## Rules
- Verify with `./scripts/check.sh`; paste the command and result in each PR.
- Report holdout numbers even when they fail. Never tune on the holdout.
- No spend, release, deploy, merge or local install without the owner.
- Self-config writes no global instruction files. Do not weaken sandboxing.
- The owner runs the Mac-only checks (real catalog, client adoption). Give exact commands.
