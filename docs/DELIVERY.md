# Delivery: who does what (5 Dec 2026)

Reads with [VISION.md](./VISION.md). Where slices differ from STUDIO-NEXT.md, this file wins.

## Surfaces
- Agent: CLI, hooks, SQLite. No UI needed.
- User: the macOS menu bar app (`ui/macos-swift/`). It must show orchestration: delegations
  (who gave what to whom), state transitions, logs, gate results, time per step, assets read.
- Setup: download the DMG from the website or GitHub, copy the app to Applications and open it. No terminal setup or developer tools in the normal app journey.
- CLI setup remains optional for developers and agent integration. The website supplies download and install guidance; it does not prove local readiness.

## Roles
| Who | Owns | Does not |
|---|---|---|
| Owner | Approvals: spend, release, deploy, deletion scope, first core set | |
| Claude Code (Mac session) | Plan, task split, review, local verification, merges the owner asked for | Large builds |
| Google Studio | Design page, core-set proposal, menu bar views; one PR per slice | Merge, release, local install |
| Router workers (`pi:*` free pools first) | Small bounded tasks in a worktree with a gate | Push, merge, send |
| Pi Rust (`pi`) | Harness the `pi:*` workers run on | Own orchestration state |

## Slices (one at a time; each ends with a stated check)
| # | Slice | Owner | Done when |
|---|---|---|---|
| 0 | Docs and selection fix on `main` | Claude Code | CI green, merged |
| 1 | Cut audit: for each candidate module, callers, routes, UI use; then cut | worker audits, Claude Code reviews | `scripts/check.sh` passes |
| 2 | Selection on the real catalog: eval from real prompts, wrong-stack hits fail | Studio | eval fails before, passes after |
| 3 | Setup entry over `init`, `doctor`, `discover`, `check`, `self-config` | Studio | clean `LINGONBERRY_HOME` reaches green `doctor` |
| 4 | Activity log from hooks and client transcripts; menu bar timeline | Studio | one real session shows reads, delegations, timings |
| 5 | Core set, read-only proposal with reasons | Studio | owner scores a replay on past prompts |
| 6 | Auto-adapt with preview, log, restore | Studio | five real gated tasks pass |

Cut candidates (unverified as unused; `server.rs` or `mcp.rs` reference several):
`chopper`, `graph_builder`, `spec_engine`, `swarm`, `channels`, `cron`, `hermes`, `watchdog`.

## Delegation through the router
- One task, one worktree, one gate command, a time limit. No gate means `unverified`.
- The caller re-runs the check before accepting a result.
- Read-only audits need no gate but the caller spot-checks the claims.
- `--gate` runs unsandboxed: use only commands written by the caller.

## Learning: reuse, do not rebuild
- Source: the installed `continuous-learning-v2` (ECC) observers and instincts.
- Checked 5 Dec: offline self-test passes; 133 observation lines; 5 instinct files.
- The observer skips analysis outside 08:00-23:00 (session guardian).
- Codex and Hermes capture still await the owner's hook consent (ticket T-20261205-13).
- Lingonberry reads instincts and outcomes as ranking evidence. It adds no second collector.
- This data is thin. Backfill from client transcripts and replay before any automatic change.

## Known selection fault
`brief "remove dead Rust modules and routes from an axum server, verify build and tests pass"`
returned `rust-engineer`, then `angular-architect` and `nextjs-developer`. Slice 2 starts here.

## Pi Rust: which one
| | `yannelli/pi-rust` | `Dicklesworthstone/pi_agent_rust` |
|---|---|---|
| On this Mac | yes, 0.12.40 (latest 0.12.41) | not found |
| Stars, 5 Dec | 44 | 2036 |
| Latest release | v0.12.41, 3 Dec | v0.9.0, 21 Nov |
| Licence | MIT | MIT plus a rider that grants nothing to OpenAI, Anthropic or anyone acting for them |

- Decision proposed: stay on `yannelli/pi-rust`.
- The rider covers running, testing and benchmarking. No benchmark was run; read the licence
  before any use with Claude or Codex in the loop.
- Fault: `recommended_pi_install_cmd` in `core/src/discovery.rs` installs the rider-licensed
  one. Change it to the build actually used. Part of slice 3.
- "Reliability delegated to Pi Rust" means worker execution. State, gates, retries and evidence
  stay in the router, so another harness can replace it.
