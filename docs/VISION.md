# Lingonberry: product vision (5 Dec 2026)

Owner direction. Where older docs disagree, this file wins.

## One line
Scan every asset the user has, learn from recent work, keep a small trusted set active,
and offer the right bundle at the right moment.

## The loop
1. **Scan** all skills, commands, hooks, loops, prompts and agents across all clients and libraries.
2. **Observe** recent work: session logs, projects, errors, gates, what was suggested and what was used.
3. **Curate** a core set of about 50 to 100 assets that can be trusted, with a reason for each.
4. **Bundle** what belongs together: skill, command, hook, loop and prompt, plus the check that proves it.
   A skill alone is not enough.
5. **Adapt** when the work changes: the next right bundle moves in, unused assets move out.
6. **Prove** it: suggested, loaded, followed, passed or unknown; time per step.

This is the first layer, not the whole product.

## What Lingonberry owns

Use the client's native agent and skill integration, the existing worker harnesses, and SQLite
for local run history. Lingonberry selects an eligible worker, applies the caller's cost and
workspace policy, and returns a durable receipt with the verification outcome. Consider replacing
a component when a repeatable test shows the replacement improves completion, latency, or
maintenance for that job.

The current priority is one reliable path from FreeHand submission to a verified result. Expand
default delegation to more clients once that path holds up on longer tasks and fresh sessions
show that agents use the results. Follow the [current acceptance checks](STUDIO-NEXT.md#remaining-acceptance-checks).

## Rules
- Scan everything; activate little. Nothing is deleted. Anything outside the core stays findable.
- Discussion and mixed prompts get no suggestion.
- Disabled assets are never suggested.
- Changes to client configuration are previewed, reversible and logged.
- Logs are analysed on the machine. Sending their text elsewhere needs the user's opt-in.
- Reuse harness assets (ECC and others). Do not build a competing catalog.
- A client still chooses natively. Lingonberry acts through what is enabled, hooks and evidence.

## Surfaces
- CLI: one interactive entry that configures everything, dry-run first, doctor.
- App: default view only; sessions, assets read (which, where, how), step timings, reliability.

## What exists and what is missing
- Exists: catalog index, `brief`, suggestion and read events, `check` audit, run records.
- Missing (unverified beyond a source search): session transcript analysis, core-set curation,
  bundles as a first-class object, per-project adaptation.

## Proof of "great"
Five real gated tasks on the owner's Mac, and an eval built from real prompts on the real catalog.
Targets for core-set quality are to be proposed in the design and approved by the owner.
