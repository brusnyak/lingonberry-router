# Lingonberry Router — Workflow & Invocation Guide (2026-12-01)

Companion to `ARCHITECTURE_STATE.md`. Concrete commands for planning, execution, and skill lookup.

---

## 1. Mental Model

Lingonberry is **constraint-first routing**, not "pick the fastest model." The flow:

```
prompt → classify task → required capabilities → hard-filter workers
      → cost-tier ceiling + approval gate → score remainder → dispatch → verify gate → record receipt
```

- **Hard filter**: any worker lacking a required capability is excluded outright, never scored (e.g. a vision-required task never routes to a non-vision worker).
- **Cost ceiling**: `cost_ceiling.max_tier` in `~/.lingonberry/capabilities.json` excludes metered/paid workers unless `--approve` is passed.
- **Score**: capability fit (dominant), cost tier (cheaper preferred), preference tie-break, provider headroom.
- OpenRouter: `--model openrouter/free` or a model ending in `:free` uses `free_tier`. Other IDs require paid approval. The requested model is classified before worker approval checks; key and catalog tier overrides cannot mark a paid OpenRouter model free.
- Routing is declarative via `~/.lingonberry/capabilities.json` (worker capabilities + cost tiers + per-task required/preferred policy), merged with probe-based inference.

You invoke through `lingonberry-core` (the static Rust binary), never by calling a worker's internal subagent directly. Lingonberry enforces key isolation, gates, receipts, and escalation.

Failure receipts preserve provider HTTP errors ahead of sandbox write warnings. A short
worker refusal with a confirmed empty diff and no passing gate is `failed` with
`failure_class=worker_refused`; other ungated output remains `unverified`.

---

## 2. Prerequisites (one-time)

```bash
cd ~/Developer/lingonberry-router/core
cargo build --release --locked          # produces target/release/lingonberry-core
./target/release/lingonberry-core init --yes   # config, token, mini-harness, pi proxy
./target/release/lingonberry-core doctor       # read-only health check
```

Config lives at `~/.lingonberry/config.json`; token at `~/.lingonberry/api.token` (0600).

---

## 3. Planning Workflow (orchestrator)

Use for decomposition, spec verification, and deciding *what* to build before dispatching execution.

### Step A — Dry-run routing receipt (no model call, no execution)
```bash
./target/release/lingonberry-core route "Refactor the auth middleware" \
    --worker claude \
    --phase plan \
    --gate test
```
Output: a JSON routing receipt with selected worker, model, exclusions, alternatives, and abstention reason. Review before executing.

### Step B — Execute (orchestrator picks worker)
```bash
./target/release/lingonberry-core run "Plan the Q1 refactor" \
    --worker claude \
    --gate build \
    --approve
```

### Step C — Fanout across workers (parallel, all keys)
```bash
./target/release/lingonberry-core fanout \
    "Review this PR for security" \
    "Review this PR for performance" \
    "Review this PR for correctness" \
    --worker pi:deepseek \
    --model deepseek-chat \
    --gate test
```

---

## 4. Execution Workflow (fast/cheap executor)

For parallel fanout / DAG branches with disjoint `path_globs` + gate checks.

| Executor | Model | Best for |
|----------|-------|----------|
| `pi:deepseek` | `deepseek-chat` | Coding, fast turns |
| `pi:nim` | `nvidia/nemotron-3.5-bolt-e4b` | Coding, low latency |
| `pi:nim` | `nvidia/nemotron-3.5-super-vl-120b-a12b` | Vision + reasoning |
| `pi:groq` | `llama-3.3-70b-versatile` | General, cheap |

**Default `pi:nim` model by task class** (when `--model` not specified):
- NIM defaults to Super across task classes. Select Ultra with `--model nvidia/nemotron-3-ultra-550b-a55b`.
- Light classes (`general_synthesis`, `summaries`, `chat`) → Super (`nvidia/nemotron-3.5-super-vl-120b-a12b`)
- Explicit `--model` always wins. Choice visible in routing receipt with reason string.

```bash
# Single task to a specific worker
./target/release/lingonberry-core run "Fix the timeout bug" \
    --worker pi:deepseek \
    --model deepseek-chat \
    --gate test

# Same prompt to N workers in parallel (NIM pool rotates keys)
./target/release/lingonberry-core fanout "Summarize this doc" "Summarize this doc" \
    --worker pi:nim \
    --model nvidia/nemotron-3.5-bolt-e4b
```

---

## 5. Skill Lookup (pre-delegation context)

Before delegating, check what skills exist and pick the right one.

```bash
# Search skills (top 5 unique, ≤1.5 KB target)
./target/release/lingonberry-core skills search "architecture" --limit 5

# Read one skill body on demand (lazy, no context bloat)
./target/release/lingonberry-core skills read architecture-designer --max-bytes 800

# Index skill vaults (refresh catalog)
./target/release/lingonberry-core skills index
```

Output fields: `id`, `name`, `description` (truncated to 120 chars), `score`, `source_kind`, `sha256`, `skill_path`, `vault_path`, `est_tokens`, `tags`.

---

## 6. Graph Orchestration (multi-agent DAGs, conditional edges, human checkpoints)

Lingonberry supports declarative multi-agent graphs: conditional edges, cycles (retry loops), human checkpoints, and nested graphs. Use for workflows that need coordination beyond a single `run`.

### Define a graph spec (JSON)

```json
{
  "id": "refactor-review",
  "name": "Refactor with security review",
  "description": "Build → security audit → gate → ship",
  "nodes": [
    { "id": "build", "label": "Build", "kind": "Agent", "worker_id": "pi:nim", "prompt": "Refactor the auth module" },
    { "id": "audit", "label": "Security audit", "kind": "Agent", "worker_id": "pi:deepseek", "prompt": "Audit the refactor for secrets" },
    { "id": "gate", "label": "Gate", "kind": "Gate", "gate_cmd": "test" },
    { "id": "checkpoint", "label": "Approve ship", "kind": "HumanCheckpoint", "prompt": "Approve shipping the refactor" },
    { "id": "ship", "label": "Ship", "kind": "Agent", "worker_id": "pi:nim", "prompt": "Open the PR" }
  ],
  "edges": [
    { "from": "build", "to": "audit", "condition": "Always" },
    { "from": "audit", "to": "gate", "condition": "Always" },
    { "from": "gate", "to": "checkpoint", "condition": "GatePassed" },
    { "from": "checkpoint", "to": "ship", "condition": "Always" }
  ]
}
```

Save as `graph.json`, then:

```bash
# 1. Create (validates: rejects unbounded cycles, allows retry cycles)
./target/release/lingonberry-core mcp <<'JSON'
{"jsonrpc":"2.0","id":1,"method":"lingonberry_graph_create","params":{"spec": <graph.json>}}
JSON

# 2. Run (topological waves; pauses at HumanCheckpoint with status WaitingHuman)
./target/release/lingonberry-core mcp <<'JSON'
{"jsonrpc":"2.0","id":2,"method":"lingonberry_graph_run","params":{"graph_id":"refactor-review"}}
JSON

# 3. Resume after human approves the checkpoint
./target/release/lingonberry-core mcp <<'JSON'
{"jsonrpc":"2.0","id":3,"method":"lingonberry_graph_resume","params":{"graph_id":"refactor-review","action":"approve","note":"looks good"}}
JSON
```

Node kinds: `Agent` (dispatch to a worker), `Gate` (run a verification command), `HumanCheckpoint` (pause for approval/reject), `NestedGraph` (sub-graph). Edge conditions: `Always`, `GatePassed`, `OutputContains`, `OnFailureRetry`.

Graphs persist in SQLite (`graph_specs` + `graph_executions` tables) and expose `/api/graphs`, `/api/graphs/:id/run`, `/api/graphs/:id/resume`, `/api/graphs/:id/status`, `/api/graphs/:id/export`, `/api/graphs/:id/critical-path`. Pi proxy forwards `x-lingonberry-graph`/`x-lingonberry-run`/`x-lingonberry-node` headers to provider calls.

---

## 7. Task Class → Skill → Gate Mapping

| Task class | Skill | Gate | Example invocation |
|------------|-------|------|-------------------|
| `engineering_build` | architecture-first-build | build | `run "..." --gate build` |
| `debug_fix` | systematic-debugging | test | `run "..." --gate test` |
| `security_audit` | secure-review-constitution | gitleaks | `run "..." --gate gitleaks` |
| `research_plan` | deep-retrieval-brief | none | `run "..."` (no gate) |
| Default | general_synthesis | — | `run "..."` |

The router auto-detects task class via `cook_prompt()` (BM25 keyword matching). You can override with `--worker` / `--gate`.

---

## 7. MCP Invocation (agent-native)

Add to your MCP client config:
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

Exposed tools: `lb_brief`, `lb_skill`, `lb_run`, `lb_fanout`, `lb_status`.

The bridge reads the existing owner token without writing it. If a forwarded call returns
`mcp_daemon_response_unknown`, inspect `lb_status` or the run history before sending it again.

Example (agent calls tool explicitly):
```
lb_brief({ task: "Refactor auth" })
lb_run({ prompt: "Refactor auth", worker: "claude", gate: "test" })
```

For OpenCode, add under `mcp.servers`:
```jsonc
{
  "mcp": {
    "servers": {
      "lingonberry-router": {
        "type": "local",
        "command": ["lingonberry-core", "mcp"],
        "enabled": true
      }
    }
  }
}
```

Or run `lingonberry-core self-config --apply` to wire all installed agents at once.

---

## 8. Worktree Isolation (per run)

```bash
./target/release/lingonberry-core run "..." --worktree
```
Creates a git worktree under `~/.lingonberry/worktrees/wt-<run_id>/`. Dispatch prepares the worktree, prints the diff, waits for approval (`--approve`), then applies. No writes without a visible patch.

---

## 9. What NOT to Do

- **Don't** invoke a worker's internal subagent directly. Use `lingonberry-core run|fanout|route`.
- **Don't** expect embedding/vector search — not implemented; skill search is BM25 FTS5 only.
- **Don't** expect agent auto-invocation — agents call tools explicitly.
- **Don't** print or log key *values* — only key slot names (e.g., `NIM_1`).

### Refresh rotated provider credentials

Run `lingonberry-core keys refresh --dry-run` to list only slot names and
`changed`/`unchanged` verdicts. Run `lingonberry-core keys refresh` to apply.
The authenticated HTTP equivalent is `POST /api/keys/refresh` (preview:
`POST /api/keys/refresh?dry_run=true`). Sources follow dispatch precedence:
process environment, global environment files, then configured fnox profiles.
Keychain labels/normalized slot suffixes and external worker field names match
source names; unnamed fields use a provider source only when unique. Missing or
ambiguous sources are unchanged. Existing JSON fields and env/YAML entries are
preserved outside the changed values. Changed files (including Linux
`secrets.env` and Keychain metadata) receive timestamped `.backup-*` copies,
then same-directory atomic replacements with mode `0600`. Unchanged files are
untouched. Keychain items use the OS update operation. Successful apply resets
key cooldowns through the existing reset behavior; previews never reset them.
Backups contain previous secrets; retain and protect them like the originals.

---

## 10. Quick Reference Card

```
# Health
lingonberry-core doctor

# What can it do?
lingonberry-core discover

# Plan (dry run)
lingonberry-core route "<prompt>" --worker claude --gate test

# Execute
lingonberry-core run "<prompt>" --worker pi:deepseek --gate test --approve

# Fanout
lingonberry-core fanout "<p1>" "<p2>" --worker pi:nim

# Skill context
lingonberry-core skills search "<query>" --limit 5
lingonberry-core skills read <skill> --max-bytes 800

# MCP bridge
lingonberry-core mcp
```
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

### Verify a retry or update

- Submit a read-only batch with `fanout --read-only --execution-timeout-s 30 --gate 'git diff --check'`
  and a workspace `--cwd`. Check the status of each branch before resubmitting anything. A
  `run_storage_unavailable` admission rejection means the branch never started. If the run's current
  status cannot be read after admission, inspect its run ID before retrying.
- `provider add` uses the running local daemon and reads the key from stdin. For a custom provider,
  pass `--base-url` and optionally `--model` if model discovery cannot choose one. Use an owned
  `--label` to distinguish key slots.
- Build with `./scripts/build_mac_app.sh --stage-only <directory>` and verify the bundle signature and
  build metadata. The installer checks the bundled daemon's identity and authenticates an MCP
  `tools/list` call before accepting an upgrade launched by the installer.
- To rehearse replacing a signed app bundle without restarting the live app, pass
  `--no-launch --applications-dir <scratch-apps> --bin-dir <scratch-bin> --backup-dir <scratch-backups>`
  to `scripts/install_app.sh --app <staged-app>`. Set `LINGONBERRY_HOME` to isolated state. Reinstall
  the backup's `previous.app` into the same scratch paths to check restoration.
- With a freshly indexed local catalog, `python3 evals/real_catalog_eval.py --release` also
  gates on held-out paraphrases and the release false-suggestion threshold.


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

The live acceptance runner also accepts any configured CLI or custom worker ID via
repeated `--worker`; `--model` is available for a single worker. It preserves temp
state/logs, checks exact outputs and applied file contents, and stops a worker after
two failures. Skipped tasks never count as success. The fixture matrix covers five
built-in CLI adapters, a custom command and unknown compatible API providers; fixture
success does not establish a real provider's availability.
