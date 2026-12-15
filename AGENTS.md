# Lingonberry Router — Agent Instructions

## Project Overview
**Lingonberry Router** — Lightweight local asset selector and reasoning router for macOS coding agents.
- Core: Rust (`core/`), single static binary `lingonberry-core`
- macOS UI: Native SwiftUI Menu Bar + Dashboard (`ui/macos-swift/` → `Lingonberry Router.app`, built via `./scripts/build_mac_app.sh --install --dmg`)
- Port: `8799` (loopback only, strict bearer token auth on sensitive & mutating routes)
- Database: SQLite WAL + FTS5 asset index (`~/.lingonberry/router.db`)
- Secrets: macOS Keychain + optional env/fnox

## Quick Start
```bash
lingonberry-core init --yes
lingonberry-core brief "fix flaky sqlite concurrency test"
lingonberry-core run "Review auth guard" --worker pi:nim --model nvidia/nemotron-3-ultra-550b-a55b
```

## Key Commands
| Command | Purpose |
|---|---|
| `check [path] [task]` | Audit prompt bloat & stale skills (`--apply --all-stale`, `--restore`) |
| `init [--force] [--yes]` | Create config, starter harness, API token, and proxy setup |
| `brief "<task>" [--hook] [--rerank]` | Return `< 1.5 KB` top-3 matched skills/commands/hooks/loops/agents (or empty on abstain) |
| `doctor` | Readiness + 24h per-worker health check (`exit 1` if configured workers cannot answer) |
| `discover` | Print discovered agents, keys, providers, and workers |
| `provider add <id> --base-url <url> [--model <m>] [--cost-tier <t>]` | Register a provider through the running local daemon. Pipe its key on stdin. |
| `provider list` | List registered providers and their key slot counts |
| `keys refresh [--dry-run]` | Re-sync persisted provider slots from configured fnox/environment sources; redacted preview, atomic 0600 file writes with timestamped backups, then key cooldown reset |
| `route "<prompt>" [--read-only]` | Compute routing receipt (dry-run) |
| `run "<prompt>" [--worker] [--model] [--gate]` | Execute task (`done` requires passing gate; ungated finishes as `unverified`) |
| `do "<task>" [--read-only] [--gate] [--dry-run]` | Plain delegation: fills worker (`pi:nim`), isolated worktree, `test` gate, playbook |
| `fanout "<p1>" "<p2>" [--worker] [--model]` | Parallel dispatch honoring explicit `--worker`/`--model` |
| `inspect <run-id>` / `kill <id\|pid>` | Inspect full logs/diff or terminate active run (`killed`) |
| `serve [addr]` | Loopback HTTP daemon (`127.0.0.1:8799`, bearer-protected `/api/*`) |
| `delegate-gate` | PreToolUse hook for the subagent tool: shows the router pick; `delegation_mode` in config = `off`/`advise` (default)/`enforce` (deny first generic spawn, identical retry passes) |
| `self-config [--apply \| --remove]` | Inspect, apply, or remove reversible MCP + hook wiring |
| `mcp` | Lean JSON-RPC 2.0 stdio MCP bridge (`5` tools) |

## Workers & Reranker
```
pi:nim         → NVIDIA NIM pool (+ optional nvidia/nemotron-3.5-rerank-1b reranker)
               Default: Super (nvidia/nemotron-3.5-super-vl-120b-a12b).
               Ultra (nvidia/nemotron-3-ultra-550b-a55b) is opt-in. Explicit --model wins.
pi:google      → gemini-2.5-flash / gemini-2.5-pro
pi:deepseek    → deepseek-chat / deepseek-reasoner
pi:groq        → llama-3.3-70b-versatile / llama-3.1-8b-instant
pi:openrouter  → openrouter/auto (metered_paid, requires --approve)
claude, codex, opencode, kilo, omp  → Local CLIs (own auth)
Any other OpenAI-compatible provider → register via `provider add <id> --base-url <url>`
```

OpenRouter tiers use one shared `harness::model_cost_tier` classifier: exact `openrouter/free` or a `:free` suffix means `free_tier`; other/missing IDs mean `metered_paid`. Key-pool status uses the worker’s configured/default model; dispatch and proxy checks use the requested model. This rule takes precedence over key/provider/catalog tier declarations.

`brief` uses local retrieval by default. Per-call `--rerank` or MCP `rerank=true` approves sending the task and matched asset metadata to the provider. Rerank failure falls back to local search.

## Lean MCP Surface (5 Tools)
Configure once (or via **Setup → Self-Config**):
```json
{"mcpServers":{"lingonberry":{"command":"lingonberry-core","args":["mcp"]}}}
```
Exposes 5 compact tools (`lb_brief`, `lb_skill`, `lb_run`, `lb_fanout`, `lb_status`) to keep agent context tiny while enforcing strict worker/model routing, gates, worktrees, and budget guards.

Self-config now wires Claude Code, Codex CLI, OpenCode (`opencode.jsonc` `mcp.servers.*`), OMP, and Cline. Run `lingonberry-core self-config --apply` to register the MCP server across all installed agents from one place.

## Configuration & Evals
- State: `~/.lingonberry/` (`LINGONBERRY_HOME`), token `~/.lingonberry/api.token` (`0600`), Keychain `lingonberry-router`
- Selection evals: `python3 evals/fts_eval.py` (fixture), `python3 evals/real_catalog_eval.py` (real catalog; needs your own installed skills), `bash evals/run_promptfoo.sh`
- Adoption (do agents call the router unprompted): `python3 evals/adoption_eval.py --client claude|codex|opencode|omp|pi|cline [--split val] [--skill]`; gate: >=0.8 trigger, <=0.1 false
- Skill hygiene: `lingonberry-core skills lint [PATHS]` (Agent Skills rules; fails on unquoted colons)
- Raw Linux check: `./scripts/linux_smoke.sh` (or `--docker` from a Mac)

## Development
Failure classification: provider HTTP errors outrank incidental sandbox warnings. Short
worker refusals without a passing gate or any confirmed Git changes are `failed` /
`worker_refused`; failed Git inspection must not be treated as an empty diff.

```bash
./scripts/check.sh
```

### Documentation sync (required on every behavior change)
Before marking a change done, check whether it alters any behavior described in these docs, and update them in the same turn:

- `docs/STUDIO-NEXT.md` — active engineering roadmap and handoff state
- `ARCHITECTURE_STATE.md` — system model, CLI commands, task class→gate mapping
- `WORKFLOW.md` — concrete invocation commands
- `AGENTS.md` — this file (smart_select, gate, eval, and worker contract)

A change that touches `core/src/` behavior without touching the docs that describe it is not done. `./scripts/check.sh` runs the test/eval suite; doc sync is a manual gate you self-enforce before calling it complete.

Worktree gate dependencies: root and depth-3 package directories borrow base `node_modules`; root `.venv` is linked and activated for gates. Gates set `CARGO_TARGET_DIR` to the base crate/workspace target (or a shared repo-hashed cache for other layouts). Dependency paths are excluded from review and applied diffs, including staged links.

### Runtime worker failures (14 Dec 2026)

Non-pinned runs retry once on the next eligible worker for `upstream_400_tool_schema`,
`provider_400`, `provider_502`, `rate_limited_429`, `key_cooling`, and `execution_timeout`,
respecting paid approval. The replacement run records `failover_from`; the original keeps
its failure and links the replacement in its steps. CLI/MCP, graph and overnight completion
consumers follow the replacement result; local CLI waits allow both attempts plus cleanup.
Three consecutive infrastructure failures
exclude a worker for 10 minutes and mark it unhealthy in snapshots. Other outcomes reset
the streak; cooldowns survive registry refresh and daemon restart via SQLite. Compact
`lb_status` snapshots omit discovered host jobs; `detail=full` retains them.


Execution deadlines are progress-aware: the first check uses the smaller of
`cli_timeout_s` and `stall_timeout_s`;
recent worker log output or `last_activity_at` extends the check by `stall_timeout_s`
(default 120s), bounded by a 3600s total cap. Callers may set `execution_timeout_s`
(5..3600) as a hard cap, including verification; `lb_fanout` forwards it to every
branch. Stalled or capped runs stop as blocked with `needs_approval`, retain their
worktree (even with no diff), and save a partial binary patch under
`~/.lingonberry/patches/`; errors distinguish `execution_stall` from `execution_cap`.
They are held for review rather than automatically retried. Every worker starts checking
inactivity after `min(cli_timeout_s, stall_timeout_s)`, retaining the hard cap and
activity extensions. An unpinned read-only `execution_stall` without a worktree
or held recovery state may fail over once under the existing paid-approval policy.
Write runs and held worktrees are never replayed on a stall. CLI and graph waits
allow the watchdog budget and bounded cleanup. Seatbelt profile setup failures
report the failing work-directory or profile path and filesystem error; runtime
denials retain the worker's stderr.

Run submission (CLI, `lb_run`, `lb_fanout`) rejects verification pipelines ending in
`tail`, `head`, `grep`, or `cat` because they can mask the command's exit code. Use
the bare gate command or `set -o pipefail; command | tail -6`. Write runs in isolated
worktrees warn when the prompt names dirty or untracked base files: workers see HEAD
only. The warning is saved in run steps, exposed as `warnings` in compact results,
and printed on CLI stderr. Worker cooldowns are saved in SQLite by worker ID and
expiry time, loaded on registry creation/refresh, and expired rows are removed;
cooldowns therefore survive daemon restarts and one-shot CLI calls.

Workers start only after SQLite records the run and its receipt together. A storage rejection returns
`run_storage_unavailable` and starts no subprocess. CLI and MCP fanout preserve input order and one
result per branch. MCP reports a mixed batch as running while any branch is active and includes the
number of failed branches. Worktree writes default to verification regardless of the suggested skill.
`fanout --execution-timeout-s` uses the same 5..3600 bounds as MCP and the HTTP fanout endpoint.
Stdio MCP clients can authenticate with read-only access to the existing owner token. If the
daemon reply is missing or invalid after forwarding, `mcp_daemon_response_unknown` means the
daemon may already have admitted the task. Check `lb_status` or run history before resubmitting.


### Shared worker contract (15 Dec 2026)

CLI/custom and compatible API workers share bounded completion/failover. Local CLIs
need no API-key capacity. Schema cooldowns apply to worker/model pairs; credential,
provider and rate-limit cooldowns apply to keys and survive restart. Explicit pins
may probe a cooled model, but cannot bypass worker-down, key, sandbox or cost guards.
Writable workers receive the caller's actual gate; the router checks it independently.
Failed gates retain work; text-only "repair" calls and duplicate API replay were removed.
Full and compact status use the same health calculation. See
[the current acceptance spec](docs/STUDIO-NEXT.md)
for scope, evidence and remaining release gates.

Checks: `./scripts/check.sh`; `cargo test --locked --manifest-path core/Cargo.toml
--test worker_contract`; `python3 scripts/reliability_smoke.py --worker pi:nim
--worker pi:groq --worker pi:google --count 20 --timeout-s 60` (isolated real workers;
no paid approval). Real-catalog eval errors now fail the gate, including negatives.
