# Studio handoff: next work (5 Dec 2026)

**Read [VISION.md](./VISION.md) and [DELIVERY.md](./DELIVERY.md) first.** Studio may make design decisions inside it. This replaces the earlier hold.

Builds on [STUDIO-HANDOFF.md](./STUDIO-HANDOFF.md) (delegation reliability). PR #10 is merged; start from `main`.

## Goal
Lingonberry governs the assets of existing harnesses (Claude, Codex, OpenCode, OMP, ECC and others).
It picks the right skill, command, hook or loop at the right time. It does not copy their catalogs.
Limit: each client still chooses natively. Control is through what is enabled, hooks, and evidence.

## What "great" means (acceptance; numeric targets are proposed)
1. Discussion or mixed prompts get no suggestion.
2. Task prompts can return suitable assets of several kinds: skill, command, hook, loop, agent.
3. Ranking uses recent work in the project.
4. A per-project profile trims the active set; trimmed assets stay findable on explicit request.
5. Disabled assets (for example anything under `agents.off/`) are never suggested.
6. Every suggestion is tracked: suggested, loaded, followed, passed, or unknown.
7. Proof: five real gated tasks on the owner's Mac, plus an eval built from real prompts.

## Measured on the installed build (0.1.1, may be older than this branch)
- `brief "what do you think about our direction, just discussing"`: abstained. Correct.
- `brief "why do we even care about ubuntu for this project"`: suggested a career-coach skill
  from an `agents.off/` folder, matched on "care, project". Fails 1 and 5. Add as a failing test first.
- `brief "the rust CI test fails on ubuntu, fix it"`: first hit `rust-build`. Reasonable.
- `doctor`: ok, 1103 external skills indexed. `pi:nim` 58 ok / 18 failed in 24h (76%), still `healthy: true`.
  Top error: empty content at `max_tokens=8192`. Other workers had no runs, so their health is untested.
- `evals/fts_eval.py` uses a fixture catalog, so a pass there says little about the real catalog.

## Order
1. Failing tests, then fixes: discussion prompt gets a suggestion; assets under `*.off` folders are indexed.
   A local fix may arrive as a separate PR; check open PRs first.
2. One design page for the VISION loop: data sources, core-set scoring, bundle format, adaptation,
   how each client is changed and restored. Record decisions and why.
3. First slice, read only: scan plus recent logs produce a proposed core set with a reason per asset.
4. Bundles, then apply with preview and restore, then evidence per session.
5. CLI entry, then the app changes.
6. Install on the Mac and run the five gated tasks.

## Rules
- One deliverable at a time. Smallest change that works.
- Do not weaken sandboxing to get tests green.
- Ask the owner before spend, install, release, deploy or merge.
- Mole (GPL-3.0) is a source of ideas only. Copy no code.
