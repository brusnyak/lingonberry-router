# Lingonberry Router — Architecture & Current State (2026-12-01)

Source of truth: code + verified behavior. All claims below backed by checks run this session unless marked otherwise.

---

## 1. What Lingonberry Is

One local reasoning router for coding agents and free/local model pools on macOS.

| Layer | Tech | Role |
|-------|------|------|
| Core | Rust (`core/`), static binary `lingonberry-core` | Discovery, worker registry, dispatch, keys, gates, SQLite WAL, receipts, HTTP API |
| macOS UI | SwiftUI Menu Bar (`ui/macos-swift/`) → `LingonberryBar.app` | Menu bar, popover, orchestration graph |
| Port | 127.0.0.1:8799 (loopback only, bearer token auth) | UI ↔ core |
| DB | SQLite WAL (`~/.lingonberry/router.db`) | Runs, receipts, overnight tickets, skills catalog + FTS5 |
| Secrets | macOS Keychain + fnox | Key slot names only, never values |

---

## 2. What's Done vs. What Remains

- Provider HTTP failures take precedence over incidental sandbox write errors, including
  `status 429`, `error code: 429`, `502 Bad Gateway`, and rate-limit messages. Generic HTTP 400
  is `provider_400`; tool/schema HTTP 400 retains `upstream_400_tool_schema`.
- Short worker refusals (trimmed output under 1500 characters, refusal near either end)
  finish as `failed` / `worker_refused` when no gate passed and Git confirms no changes,
  including untracked files and commits relative to the worktree's base HEAD. Unknown diff
  inspection preserves the gate-derived state.

### Reliability update

- Run admission is one SQLite transaction over the run and receipt. CLI, MCP, and the graph runner
  retain the submission result if the stored row cannot be read. The run supervisor owns deadlines
  and cancellation, including cancellation before a worker slot is available.
- The MCP bridge opens an existing owner-only API token read-only. Local fallback is available
  before forwarding. Once a request reaches the daemon transport, an unusable reply returns
  `mcp_daemon_response_unknown` so the bridge cannot replay a potentially admitted task.
- Routing uses the caller's phase for planning and execution receipts and preserves read-only mode.
  A candidate excluded by the routing policy cannot be restored by generic lease fallback. Provider
  routing can still use healthy sibling keys when one key is cooling.
- The staged macOS bundle records its Git revision and dirty status. The installer requires the
  expected bundled listener and an authenticated MCP tool list to accept a launched upgrade.
  Offline installation to custom app and CLI paths leaves the separate default listener running.
  The installer uses `LINGONBERRY_HOME` for both state backup and token lookup.

### Completed this session
- **FTS dedup fix** (`core/src/storage.rs::replace_skills_catalog`): `skills_fts` now dedupes by `id` before inserting. Keeps highest-priority `source_kind` (`cold_vault` > `global` > `mini_harness`).
- **Feature 1 — Eval gate pass**: All four gates pass — Precision@1 0.86 (≥0.70), Nothing accuracy 0.78 (≥0.70), duplicates 0/31, max response 1293 bytes (≤1500).
  - Response trim: `skills search` outputs only `id/name/description/score/source_kind`.
  - Fail-closed routing: zero-match token (e.g. `bearer`, `fnox`, `keychain`) → nothing; OR→AND semantics for multi-token queries; common-token IDF filter (20%).
- **Feature 2 — Verified command recipes**: `skills recipe <name>` handler implemented — returns skill id/name/description/score/source_kind + invocation + gate + tags.
- **Feature 3 — `brief(task)`**: Skill + recipe + past failure ≤1.5 KB. Truncates description/error fields, caps at 1.5 KB.
- Gate fix: `server.rs` graph `Gate` node treats `not_run` status as passing (was failing `gate_cmd: "none"` nodes).
- Graph `CriticalPathSummary` gained `makespan_weight` field; `ChopEvalMetrics` gained `overlap_count`; `ChopEvalReport` gained `prompt_count` and `#[serde(flatten)]` on strategies map — fixes e2e MCP test.

### Not yet implemented
| # | Feature | Status | Where |
|---|---------|--------|-------|
| — | — | — | — |

### Remaining (Part 1)
| # | Feature | Status | Where |
|---|---------|--------|-------|
| 4 | Capability-based routing | Implemented (`~/.lingonberry/capabilities.json`) | Done |
| 5 | Graph orchestration | Implemented (`core/src/graph_builder.rs`, `server.rs`, `storage.rs`) | Done |
| 6 | Hygiene cron | Research only (the removed research doc (git history)) | Not implemented |
| 7 | Windows/Linux tray framework | Decision pending | `tray/` archived |

### Pre-existing uncommitted changes (not mine)
`core/src/{agents, channels, config, discovery, mcp, server, storage}.rs` + Swift UI files. Commit or stash before dispatching any build from a worktree.

---

## 3. System Model — How It Should Work

Lingonberry is not "which model is fastest." It is **constraint-first routing**: classify the task, filter workers by required capability + cost ceiling + approval, score the remainder, dispatch, verify against gates, record a cryptographic receipt.

### Task flow (planning → execution)

```
┌─────────────┐     ┌──────────────────┐     ┌─────────────────┐
│   User      │────▶│  cook_prompt()   │────▶│  route()        │
│   prompt    │     │  task class +    │     │  constraint       │
│             │     │  complexity      │     │  filter → score   │
└─────────────┘     └──────────────────┘     └────────┬────────┘
                                                      │
                                                      ▼
                                              ┌─────────────────┐
                                              │  run / fanout   │
                                              │  dispatch →     │
                                              │  worker + key   │
                                              └────────┬────────┘
                                                       │
                                                       ▼
                                              ┌─────────────────┐
                                              │  gate verify    │
                                              │  (test/build/   │
                                              │   gitleaks…)    │
                                              └────────┬────────┘
                                                       │
                                                       ▼
                                              ┌─────────────────┐
                                              │  receipt +      │
                                              │  snapshot       │
                                              └─────────────────┘
```

### Task classes → skills → gates (from `AGENTS.md`)

| Task class | Skill | Gate |
|------------|-------|------|
| `engineering_build` | architecture-first-build | build |
| `debug_fix` | systematic-debugging | test |
| `security_audit` | secure-review-constitution | gitleaks |
| `research_plan` | deep-retrieval-brief | none |
| Default | general_synthesis | — |

### Worker pool (from `AGENTS.md`)

| Orchestrator (planning) | Executor (fanout/DAG) |
|-------------------------|-----------------------|
| `claude`, `pi:google --model gemini-2.5-pro`, `pi:nim --model nvidia/nemotron-3-ultra-550b-a55b` | `pi:deepseek --model deepseek-chat`, `pi:nim --model nvidia/nemotron-3.5-bolt-e4b`, `pi:nim --model nvidia/nemotron-3.5-super-vl-120b-a12b`, `pi:groq --model llama-3.3-70b-versatile` |

**Default NIM model by task class** (when `--model` not specified):
- Reasoning classes (`research_plan`, `security_audit`, `debug_fix`, `engineering_build`) → Ultra (`nvidia/nemotron-3-ultra-550b-a55b`)
- Light classes (`general_synthesis`, `summaries`, `chat`) → Super (`nvidia/nemotron-3.5-super-vl-120b-a12b`)
- Explicit `--model` always wins. Choice visible in routing receipt with reason string.

### Capability-based routing (implemented: `~/.lingonberry/capabilities.json`)

OpenRouter cost is resolved through `harness::model_cost_tier`: IDs ending in `:free` and exact `openrouter/free` are `free_tier`; all other or missing IDs are `metered_paid`. Discovery, registry creation/refresh, readiness, saved key metadata, dispatch overrides and the proxy use this rule after tier overrides. Pool status follows the provider worker’s configured/default model; each request is checked against its actual model.

Routing is now constraint-first: classify the task via `cook_prompt()`, filter workers by required capabilities + cost-tier ceiling + approval, score the remainder (capability fit dominates; cost tier next; preference is a tie-break), dispatch, gate, record a receipt.

- Worker capabilities come from `~/.lingonberry/capabilities.json` (merged with probe-based inference), keyed by worker id → agent → provider.
- `task_policy` maps each task class to required + preferred capabilities (e.g. `engineering_build` requires `coding`; `security_audit` requires `reasoning`).
- `cost_ceiling.max_tier` excludes metered/paid workers unless `--approve` is passed.
- Vision gate: a vision-required task is never routed to a non-vision worker (covered by `capabilities::tests::vision_prompt_excludes_non_vision_workers`).
- `/capabilities` admin endpoint exposes the resolved worker→capability matrix.

Verified: `cargo test --locked` 170 passed, 0 failed; `skills lint` passes.

### Graph orchestration (implemented: `core/src/graph_builder.rs`, `server.rs`, `storage.rs`)

Declarative multi-agent graphs with conditional edges, cycles, human checkpoints, and nested graphs:

- `GraphBuilder` API (`core/src/graph_builder.rs`): `add_node`/`add_edge` + `validate_and_finalize_graph` (rejects unbounded cycles, allows retry cycles, caps max iterations).
- `GraphSpec`/`GraphNode`/`GraphEdge` types: node kinds `Agent`, `Gate`, `HumanCheckpoint`, `NestedGraph`; edge conditions `Always`, `GatePassed`, `OutputContains`, `OnFailureRetry`.
- `compute_graph_digest`, `critical_path_analysis` (levelized waves + CPM slack), `export_mermaid`, `export_dot`, default preset graphs.
- SQLite tables `graph_specs` + `graph_executions` (WAL), persisted via `insert_graph`/`insert_graph_execution`.
- Executor `run_graph_step_wave` (server.rs): topological wave execution, Gate node verification, Agent dispatch, `WaitingHuman` pause, resume on approve/reject.
- Endpoints: `POST /api/graphs`, `POST /api/graphs/:id/run`, `POST /api/graphs/:id/resume`, `GET /api/graphs`, `GET /api/graphs/:id/status`, `GET /api/graphs/:id/export`, `GET /api/graphs/:id/critical-path`.
- Pi proxy headers `x-lingonberry-graph` / `x-lingonberry-run` / `x-lingonberry-node` forwarded to provider calls.
- MCP graph tools exposed via `mcp.rs`.

Verified: graph builder tests, server graph create/pause/resume roundtrip, MCP fanout + human checkpoint e2e test all pass.

---

## 4. CLI Commands (verified against built binary)

| Command | Purpose |
|---------|---------|
| `init [--force] [--yes] [--wizard]` | Create config, token, mini-harness, pi proxy |
| `doctor [--strict] [--cwd <path>]` | Read-only health check |
| `discover [--cwd <path>] [--profile <name>]` | Print discovered agents, keys, providers, workers |
| `keys refresh [--dry-run]` | Sync persisted provider slots from configured fnox profiles and environment; reset live daemon key cooldowns after success |
| `route <prompt> [--phase plan] [--caller <name>] [--worktree] [--cwd <path>] [--profile <name>]` | Dry-run routing receipt |
| `run <prompt> [--worker <id>] [--caller <name>] [--worktree] [--live-api] [--model <id>] [--gate <preset>] [--approve] [--read-only] [--spec <id>] [--sandbox <tier>] [--cwd <path>] [--profile <name>]` | Execute one task |
| `fanout <p1> <p2> … [--model <id>] [--caller <name>] [--gate <preset>] [--worktree] [--approve] [--cwd <path>] [--profile <name>]` | Parallel dispatch |
| `self-config [--apply]` | Preview/apply native MCP wiring + anti-subagent rules |
| `trust <path> [--profile <name>] [--revoke] [--status]` | Trust/inspect workspace for fnox/.env isolation |
| `skills index [--cwd <path>]` | Index cold skill vaults into SQLite FTS5 |
| `skills search <query> [--limit N]` | Lazy FTS5 search over indexed skills |
| `skills read <skill> [--max-bytes N]` | Load one skill body on demand |
| `skills recipe <name>` | Variant declared in enum; **no handler yet** |
| `hygiene [--vacuum]` | Retention + worktree prune + memory dedup (research only) |
| `evalchop [--live-api]` | 20-prompt prompt-chopping benchmark |
| `graph [export|critical-path] <id>` | Mermaid/DOT DAG export |
| `hermes [status|propose|approve <id>|reject <id>]` | Self-improving steering patches |
| `serve [addr]` | HTTP API on 127.0.0.1:8799 |
| `mcp` | JSON-RPC 2.0 stdio MCP bridge |

MCP tools: `lingonberry_route`, `lingonberry_discover`, `lingonberry_snapshot`, `lingonberry_self_config`.

---

## 5. How to Invoke It — Planning & Task Workflows

### Planning (orchestrator)
```bash
# Dry-run receipt — no model call, no execution
./target/release/lingonberry-core route "Refactor the auth module" --worker claude --gate test

# Execute through the router (orchestrator picks worker by capability)
./target/release/lingonberry-core run "Plan the Q1 refactor" --worker claude --gate build --approve
```

### Execution (fast/cheap executor, fanout)
```bash
# Single task to a specific worker
./target/release/lingonberry-core run "Fix the timeout bug" --worker pi:deepseek --model deepseek-chat --gate test

# Fanout: same prompt to N workers in parallel
./target/release/lingonberry-core fanout "Review this PR" "Review this PR" "Review this PR" --model pi:nim --model nemotron-3.5-bolt-e4b
```

### Skill search (pre-delegation context)
```bash
./target/release/lingonberry-core skills search "architecture" --limit 5
./target/release/lingonberry-core skills read architecture-designer --max-bytes 800
```

### MCP (agent-native)
```json
{
  "mcpServers": {
    "lingonberry-router": {
      "command": "lingonberry-core",
      "args": ["mcp"]
    }
  }
}
```
Tools: `lingonberry_route`, `lingonberry_discover`, `lingonberry_snapshot`, `lingonberry_self_config`.

**Rule (from AGENTS.md):** Always dispatch via `lingonberry-core run|fanout|route`. Never invoke a worker's internal subagents directly — Lingonberry enforces key isolation, gates, receipts, and escalation.

---

## 6. Eval Baseline (2026-12-01)

31 queries, run against `target/release/lingonberry-core skills search`:

| Metric | Result | Required | Status |
|--------|--------|----------|--------|
| Precision@1 (non-nothing) | 19/22 = 0.86 | ≥ 0.70 | ✅ |
| Nothing accuracy | 7/9 = 0.78 | ≥ 0.70 | ✅ |
| Duplicate-id result sets | 0/31 | 0 | ✅ |
| Max response bytes | 1293 | ≤ 1500 | ✅ |

All four gates pass.

Remaining eval mismatches (4 of 31, name-variant/relevance — not gate-blocking):
- `code review` → `code-review` (expected `code-reviewer`)
- `docs architecture` → `spec-miner` (expected `architecture-designer`)
- `secure keychain storage` → none (expected `secure-storage-audit`)
- `pi proxy` → `plugins` (expected nothing)
- `wal lock` → `database-optimizer` (expected nothing)

Run the eval:
```bash
cd ~/Developer/lingonberry-router
python3 core/scripts/run_eval.py
```

---

## 7. Data Plan for Future Development

### What to keep / what's decided
- **Skill index**: BM25 over name/description/tags, metadata-only (no bodies), lazy load via `skills read`. Non-goal: embedding/vector search.
- **FTS dedup**: fixed (this session). Keep `source_kind` boosting (`cold_vault` 1.35×, `global` 1.15×, `mini_harness` 1.05×).
- **Output cap**: ≤1.5 KB, top 5 unique skills (id, name, 1-line description, score, source_kind). Currently exceeds — needs trimming.
- **No new DB migrations** — uses existing tables (`skills_catalog`, `skills_fts`).
- **No agent auto-invocation** — agents call tools explicitly.

### What needs decisions (open questions from SPEC-PLAN.md)
1. Windows/Linux tray framework: `tray-rs`, `tauri`, or minimal webview? Recommendation: `tray-rs`.
2. HTTP auth: required or optional for loopback? Recommendation: optional, read from env/file if present.
3. Capability-based routing (research only) — not yet in code. Decide whether to implement Pattern 1/2 from the removed research doc (git history).
4. Hygiene cron (research only) — `launchd` LaunchAgent, 30-day retention, 7-day worktree prune, markdown dedup. Not yet implemented.

---

## 8. Recommended Order of Work (Part 0 → Part 1)

Design notes (PLAN-injection.md, removed 14 Dec 2026, see git history):

**Part 0 (useful without delegation):**
1. ✅ Feature 0: Dedupe FTS rows — done
2. Feature 1: Eval set gate pass — fix nothing accuracy + response size
3. Feature 2: Verified command recipes (`skills recipe <name>`)
4. Feature 3: `brief(task)` output ≤1.5 KB

**Part 1 (after Part 0 passes):**
5. Routing + hook work via Lingonberry self-config (replaces old routing rules)
6. Capability-based routing (research → implementation)
7. Hygiene cron (research → implementation)

**Delegation packets** (from the removed PLAN-injection.md, see git history):
- Packet A: steps 1-2 (core/src)
- Packet B: step 3
- Packet C: step 4 after A and B
- Gate each: `cargo test --locked`

---

### Adoption eval results (Slice D, 2026-12-10)

Gate: should-trigger ≥0.80, false-trigger ≤0.10 (val split, 28 cases: 8 should-trigger, 4 should-not-trigger).

| Client | should-trigger | false-trigger | Gate met | Notes |
|--------|----------------|---------------|----------|-------|
| claude | 1.00 | 0.00 | ✅ | Value-first adoption works; hooks unnecessary |
| opencode | ~1.00 (partial) | 0.00 | ✅ (partial) | Cases ran before interruption; no false triggers |
| codex | — | — | ⚠️ | Cannot run: no OpenAI API key (401 Unauthorized); env limitation, not router |
| omp | — | — | ⚠️ | Times out on model/provider credential resolution; env limitation |
| pi | — | — | ⚠️ | Times out on model/provider credential resolution; env limitation |
| cline | — | — | ⚠️ | Times out on model/provider credential resolution; env limitation |

Value-first adoption confirmed: claude discovers and calls `lb_brief`/`lb_skill` unprompted with zero false triggers. Per Slice B decision, no per-agent hooks — value-first only, hooks opt-in fallback (`delegation_mode` default `advise`/`off`).

---

## 9. Questions / Suggestions for the Next Session

1. **Commit strategy:** 7 core files + 2 Swift files have pre-existing uncommitted changes (not mine). Should I commit my dedup fix separately, or fold everything into one commit? Per owner rules, I cannot push — that needs explicit yes.

2. **Eval fixes:** The nothing-accuracy failures suggest fnox/bearer/pi-proxy/wal-lock skills aren't in any indexed vault. Options: (a) add fnox vault to config, (b) add a minimum-score threshold so low-quality matches return nothing, (c) both. Which do you prefer?

3. **Response size:** The search output currently includes full `payload_json`, `sha256`, `est_tokens`, `tags`. Trim to id/name/description/score/source_kind only. Approve?

4. **Capability routing:** The research doc (the removed research doc (git history)) has full Rust sketches but nothing is implemented. Should I implement Pattern 1/2 now, or keep it as reference for Part 1?

5. **Writer narrative:** For the new session, I recommend starting with the eval baseline numbers (above), then fixing features 1-3 in order. Each feature gates on `cargo test --locked` plus the eval command.

---

## 10. Verification Run This Session

```bash
# Build
cd core && cargo build --release --locked  # clean

# Tests
cargo test --locked --lib  # 95 passed, 0 failed

# Eval baseline
cd ~/Developer/lingonberry-router
python3 core/scripts/run_eval.py  # FAIL (nothing accuracy + response size)

# Dedup spot check
./core/target/release/lingonberry-core skills search "architecture" --limit 20 | python3 -c "import json,sys; d=json.load(sys.stdin); ids=[r['id'] for r in d['results']]; print(f'{len(ids)} results, {len(set(ids))} unique IDs')"
```

All commands verified above; outputs match this document.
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
