# Lingonberry Router — Ideal-State Architecture, Reuse Blueprint, User Journey & Utilizations

**Date:** 2026-12-04  
**Status:** Design, Critique & Blueprint (Pre-Implementation Lock)  
**Canonical Companions:** [`docs/STUDIO-HANDOFF.md`](./STUDIO-HANDOFF.md) · [`docs/PRODUCT-UX-SPEC.md`](./PRODUCT-UX-SPEC.md) · [`ARCHITECTURE_STATE.md`](../ARCHITECTURE_STATE.md)

---

## 1. The Thesis: What Lingonberry Actually Is (and Is Not)

Lingonberry is **not** a wrapper around one LLM API and **not** a bloated autonomous framework trying to replace `claude`, `codex`, `opencode`, or `pi`.

Its ideal state is a **tiny, high-trust local control plane & execution harness** with two indivisible halves:
1. **Context Broker (Before & During Thought):** Keeps host coding agents (`Claude Code`, `Codex`, `OpenCode`, `Pi`) boot-light (`lb_brief` ≤ 1.5 KB, cold skill/agent vault with FTS5 search, lazy on-demand loading, 5 compact MCP tools, and plain-Git shared memory).
2. **Verified Execution Harness (During & After Action):** Turns any delegated single task, parallel fanout, or DAG into an **isolated, live-streamed, killable, gated, and actually-applied** outcome—never silently downgrading edits to markdown advice or marking ungated work `done`.

If either half fails, the product fails: a fast context broker with broken delegation produces hallucinated orchestration; a reliable harness that injects 40K tokens on startup causes context rot before work even begins.

---

## 2. Brutal Self-Roast of Our Current Codebase & Previous Plan

### A. What Is Broken in the Repo Today (7-Day Reality Check)
1. **Theatrical Greenwashing (`doctor` & `/health`):** `GET /health` returns `{ ok: true }` unconditionally. `doctor` (`main.rs:405`, `server.rs:4546`) checks whether `api.token` exists and whether key *names* exist in discovery—never resolving key values, probing endpoints/models, checking nested Seatbelt issues, or reading 24h worker pass rates. Meanwhile `Registry` health/cooldowns live in process memory (`registry.rs`), giving every CLI invocation total amnesia.
2. **Fake `"done"` (11 / 344 `done` runs had a passed gate):** `state_after_gate` (`server.rs:2121`) marks `not_run` as `Done` when `gate == None`, `dispatch_run_async` (`server.rs:783`) discards `cooked.gate_policy`, and `auto_promote_dag` (`server.rs:3023`) marks parent runs `Done` in **1 ms** (`deferred_to_dag`) before child work even starts.
3. **Write-Only Merge Queue ("Drafted, Not Applied"):** `server.rs:2257` calls `swarm.enqueue_merge(...)`, while `swarm.mark_merge_status` (`swarm.rs:195`) has **zero callers**. Nothing drains `merge_queue`, rebases worktrees, or applies patches back to the repo. And `GraphNodeKind::Gate` (`server.rs:3912`) runs gates in `current_dir()` instead of inside child worktrees.
4. **Silent Downgrade to Tool-Less Text Replies:** `server.rs:1520-1525` falls back to bare HTTP `chat/completions` (`agents.rs:2038`, zero filesystem/bash tools) when `pi`/local proxy isn't active—producing prose plans on `apply` prompts.
5. **Workers Sabotaging Themselves:** `lean_pi_args` (`server.rs:2110`) strips skills/MCP/context *only* for `groq`, leaving `nim`/`google`/etc. to preload host assets and crash 14× on YAML frontmatter (`serde_yaml` colon errors). `server.rs:1589` nests `codex --sandbox read-only` inside `/usr/bin/sandbox-exec`, triggering Darwin nested `sandbox_apply` EPERM and `PATH alias` exits.
6. **Fanout & Proxy Misrouting:** `lb_fanout` (`mcp.rs:88`) and `Commands::Fanout` (`main.rs:202`) have **no `worker` parameter**; `dispatch_fanout_batch` forces `pi:nim` whenever any `model` is set or sprays round-robin onto `google`/`groq`; `post_v1_chat_completions` (`server.rs:5098`) silently falls back to `nim` on unrecognized model IDs; speculative model IDs (`gemini-4-neon`, `deepseek-v4-flash`, `qwen/qwen3.8-27b`) trigger `404`s.
7. **Blind Execution & Amnesiac Kill:** `child.wait_with_output()` (`server.rs:1722`) buffers stdout/stderr until exit (zero live heartbeat → false 120s stalls), and killing a hung run (`server.rs:2077`) saves `output: None`, destroying the diagnostic log. `terminate_recorded_child` (`server.rs:2695`) only sends `SIGTERM` to the top PID—orphaning child shells/tests.

### B. Self-Roast of Our Own Initial Design (6 Real-World Traps Caught)
Even after drafting our first improvement plan, six major blind spots emerged under scrutiny:

| # | Blind Spot in Earlier Plan | What Breaks in Real Usage | Required Design Correction |
|---|---|---|---|
| 1 | **The Cold-Build Worktree Bomb** | Spawning 3–5 parallel `git worktree`s for Rust/Swift/Node leaves `target/`, `node_modules/`, and `.build/` empty. Every `cargo test` recompiles from zero → hits 120s+ timeouts and burns 10–20 GB disk; `npm test` fails (`command not found`). | Seed worktrees on macOS using **APFS copy-on-write clones (`cp -c -R`)** for `target/` (plus per-worktree isolated `CARGO_TARGET_DIR`) and read-only symlink/CoW for `node_modules/` & `.build/` (Btrfs/XFS `--reflink=auto` on Linux). Zero extra initial disk blocks; <1s warm incremental builds. |
| 2 | **Uncommitted Local Work Blind Spot** | `WorktreeHandle::create` checks out `HEAD`. As `NEXT-SESSION.md` warned, if the developer has uncommitted edits in their repo, a `HEAD` worktree tests & patches stale code! | Detect dirty state before worktree creation. Unless `--from-head` is set, snapshot tracked+untracked non-ignored workspace diff into the worktree base branch (recording `base_head` + `dirty_snapshot_sha`) or warn/fail loudly before running stale work. |
| 3 | **`merge-tree` Needs Committed Worktree Snapshots** | CLI workers (`pi`, `codex`, `claude`) leave edits uncommitted in `wt-<run_id>`, while `git merge-tree --write-tree` only merges commit OIDs. | On worktree gate pass, auto-commit the worktree state onto ephemeral branch `lb/<run_id>` (`git add -A && git commit --no-verify ...`), run `git merge-tree --write-tree HEAD lb/<run_id>` in memory/objects, and check main working tree dirty-file overlap before applying. |
| 4 | **Host Client Startup Bloat Still Lives Outside `pi`** | Stripping `pi` with `--no-skills` doesn't slim down the user's primary **Claude Code / Codex / OpenCode** session if 40 native skills/subagents (`~/.claude/skills/`, `~/.claude/agents/`) and bloated `CLAUDE.md`/`AGENTS.md` still load on boot. | Expand `lingonberry check` to audit & archive **native skills, commands, hooks, and subagent definitions** across Claude/Codex/OpenCode into `~/.lingonberry/archive/` (searchable via FTS5), trim root `.md` files to compact pointers, pair with Anthropic’s **Tool Search / `defer_loading`** pattern, and benchmark exact startup tokens with vs. without Lingonberry. |
| 5 | **28-File Feature Sprawl Threatens Minimalism** | `core/src/` has 28 files (`channels.rs`, `spec_engine.rs`, `hermes.rs` auto-patching, `stores.rs`, `auto_promote_dag`) while core `fanout`/`doctor`/`kill` were broken. Active `hermes_auto_propose` spams patch badges from blocked runs; `auto_promote_dag` fakes parent completion. | Quarantine non-essential modules (`channels`, `spec_engine`, `hermes` auto-patches, `auto_promote_dag`) behind explicit opt-in config (`false` by default). Keep the hot orchestration path relentlessly small, deterministic, and inspectable. |
| 6 | **Vendor-Trapped Memory Instead of Shared Git Files** | Current `append_shared_memory_note` writes opaque state to `~/.lingonberry/` off-repo, while Claude/Codex each keep separate private memory stores (`STUDIO-HANDOFF.md` Goal 4). | Standardize shared project memory as **plain, concise Git-tracked files** (e.g. `.lingonberry/memory/notes.md` + structured JSONL/ledger or `PROGRESS.json`), indexed lazily into `lb_brief` so Claude, Codex, OpenCode, and Pi share identical facts across sessions and teammates. |

---

## 3. Deep Research Synthesis & Reuse Catalog

### A. Research Takeaways Applied to Lingonberry
1. **Anthropic — *Effective Context Engineering for AI Agents* & *Advanced Tool Use*:**
   - **Attention budget & context rot:** Accuracy drops rapidly past ~30–50 loaded tool definitions or noisy multi-kilobyte system preambles; keeping deferred catalogs outside initial prompts cuts tool overhead by ~85% (e.g., ~55–77K → ~1–9K tokens) *while preserving prompt-cache prefixes*.
   - **Just-in-time retrieval:** Surface compact identifiers + metadata (`lb_brief` ≤ 1.5 KB) and load full `SKILL.md` or architectural notes only when active.
   - **Isolated sub-agent windows + shift-work external state:** Sub-agents run in clean isolated loops (`--no-skills`, worktree) and return short structured summaries + diff stats + gate verdicts, persisting multi-wave progress to external structured state (`PROGRESS` / Git commits).
2. **Claude Code / Codex / Pi / OpenCode Native Primitives:**
   - **Claude Code Hooks (`SessionStart`, `UserPromptSubmit`, `PreToolUse`, `SubagentStart`, `SubagentStop`):** Enable deterministic pre-prompt brief injection (`<1.5 KB`), optional tool guardrails, and post-subagent verification gates natively.
   - **Native JSONL Streams Across All 4 CLIs:** `pi --mode json` (`--mode rpc`), `codex exec --json`, `claude -p --output-format stream-json --verbose`, `opencode run --format json` all output structured events (tool calls, edits, token counts, final results) in real time—plus emerging **Agent Client Protocol (ACP)** convergence across Zed/JetBrains/CLIs.
3. **Ecosystem Tools & Crates to Reuse Directly:**

| Need | Reuse Target | Why Reuse Instead of Writing Custom |
|---|---|---|
| **Process-group lifecycle & tree kill** | **`process-wrap`** (`tokio::ProcessGroup` + `KillOnDrop`) + bundled **`sysinfo`** | Guaranteed `-pgid` cleanup on Unix / Job Objects on Windows; prevents orphaned `cargo`/`node`/`vitest` trees; `sysinfo` stays strictly for post-restart orphan `(pid, start_time)` verification. |
| **Live progress, tokens & crash recovery** | **Unified ~150-line NDJSON Stream Adapter** over native `--mode json` / `--json` / `stream-json` | Replaces blind `wait_with_output()`; fixes false 120s stalls with real byte/event heartbeats; preserves full session transcript even when killed mid-flight. |
| **Parallel worktree speed on macOS/Linux** | **APFS CoW clones (`cp -c -R`)** / Linux `--reflink=auto` + **`CARGO_TARGET_DIR`** + **`WorktreeHandle`** | Avoids multi-minute cold rebuilds and disk bloat in parallel worktrees without external daemons (`ferry` pattern in ~30 lines of Rust). |
| **Safe merge & conflict detection** | **Git 2.38+ `git merge-tree --write-tree`** + **`git worktree`** | Pure Git-object conflict check against `HEAD` with zero mutation of user’s working directory until proven clean. |
| **Skill / asset ranking & evals** | **Bundled `rusqlite` FTS5** + **`core/scripts/run_eval.py`** (testing real Rust binary) | Eliminates Python/Rust drift in `evals/fts_eval.py`; zero heavy vector DB dependencies. |
| **MCP protocol (later cleanup)** | **`rmcp` (Official Rust MCP SDK)** (Stage 3 option) | Replaces ~1,000 lines of hand-rolled `mcp.rs` boilerplate if adding live MCP `resources/updated` steering push. |
| **Smaller/faster Rust binary** | **Rust 2024 Edition** + **`[profile.release]`** (`lto = "thin"`, `strip = true`, `panic = "abort"`, `codegen-units = 1`) + `rust-lld` (Linux) | Shrinks `lingonberry-core` inside `Lingonberry Router.app` cleanly with zero logic changes. |

---

## 4. The Ideal State Architecture

```text
  CALLER CLI (Claude / Codex / OpenCode / Pi / Shell)
     │
     ├─► Startup Context Diet (`check --apply` migrated cold skills/agents → FTS5 vault)
     ├─► Prompt Turn (`UserPromptSubmit` / `lb_brief` ≤ 1.5 KB → lazy `lb_skill` + Git memory)
     │
     ▼
  LINGONBERRY CORE (127.0.0.1:8799 · Bearer Auth · SQLite WAL Single Source of Truth)
     │
     ├──► 1. Policy & Constraint Filter (trusted caller, Keychain/fnox scope, paid guard,
     │       explicit worker/model check, read-only vs apply intent, persisted 24h health)
     │
     ├──► 2. Dispatcher (`run` | `fanout` | explicit `DAG`)
     │       ├─ mode=inspect (`read-only`) ─► sandboxed read tools, destructive-mentions allowed
     │       └─ mode=apply                  ─► capability check (tools required) → Worktree +
     │                                         APFS CoW warm cache + PathLease lock
     │
     ├──► 3. Supervised Execution (`process-wrap` -pgid)
     │       └─ Native JSONL stream → ~/.lingonberry/logs/<run_id>.jsonl + heartbeat + live UI
     │          (Kill -pgid preserves 100% partial logs + worktree diff anytime)
     │
     ├──► 4. Truthful Verification Gate (inside worktree!)
     │       ├─ No-op detector (`apply` with 0 diff → failed/retry, never `done`)
     │       ├─ Gate command (`test` / `build` / `gitleaks` / custom)
     │       └─ `done` ONLY if gate passed; else `unverified` / `failed` / `killed`
     │
     └──► 5. Serial Merge / Apply Queue (`git commit wt → git merge-tree → re-gate → apply`)
             ├─ Main tree clean & conflict-free ─► auto-apply, prune worktree, state=`merged`
             ├─ Main tree dirty or conflict     ─► hold as `ready_to_apply` / `conflict`
             └─ Compact Handoff + Plain Git Memory update (`.lingonberry/memory/` / `PROGRESS`)
```

### Key Architectural Invariants
1. **Honest Status Taxonomy:** Every run ends in one unmistakable state: `done` (gate passed + applied if write), `unverified` (worker succeeded, no gate verified), `failed` (typed error code: `401_auth`, `404_model`, `empty_reasoning`, `yaml_parse`, `sandbox_eperm`, `stall_timeout`, `no_changes_applied`, `gate_failed`), `blocked` (policy/approval/scope), `killed` (user-terminated `-pgid`, partial log preserved), or `escalated`.
2. **Zero Silent Overrides or Fallbacks:** Explicit `--worker` / `--model` in CLI, MCP `run`, or MCP `fanout` is honoured end-to-end or rejected immediately with eligible alternatives. Proxy `/v1/chat/completions` never silently routes unknown models to `nim`.
3. **One Persistent Source of Health:** `Registry` cooldowns, 24h per-worker success rates, and `/models` probe cache live in SQLite—shared identically by `doctor`, `route`, `run`, `fanout`, `serve`, and SwiftUI.
4. **Minimalism at Every Layer:** 5 MCP tools (`lb_brief`, `lb_skill`, `lb_run`, `lb_fanout`, `lb_status`), compact `<1.5 KB` brief responses, compact run receipts (`--compact`), uncluttered menu-bar rows with instant drill-down.

---

## 5. The Complete User Journey (End-to-End)

### Stage 0 — Install & Truthful Setup (First 3 Minutes)
1. **Install:** Run `get.sh --wire` or open `Lingonberry-Router.dmg` → drag to `/Applications`. Bundle launches `LingonberryBar` menu bar app + starts authenticated loopback `lingonberry-core serve` (`127.0.0.1:8799`, `0600` bearer token).
2. **Add Keys & Local CLIs:** Open **Setup → Keys** (or CLI/fnox) and store NIM / Google / Groq / DeepSeek / OpenRouter slots in macOS Keychain (`kc:<provider>:<label>`).
3. **Live Preflight (`lingonberry doctor`):** Actually tests token presence, resolves Keychain/fnox slots (without printing secrets), hits `/models` or lightweight health probes, flags broken models/unauthenticated slots, verifies `pi`/`codex`/`claude`/`opencode` binaries, and displays 24h per-worker pass rates. Fails `exit 1` if configured workers cannot answer.

### Stage 1 — Workspace Context Diet (Turning 40K Boot Bloat into ~2K)
1. Run `lingonberry check .` inside any project.
2. Lingonberry audits `CLAUDE.md`, `AGENTS.md`, `.cursorrules`, `.claude/skills/`, `.claude/agents/`, `.codex/skills/`, `.config/opencode/skills/`, and active MCP schemas.
3. With one approval (`lingonberry check --apply --all-stale` or SwiftUI click), dormant/duplicate skills, agents, and commands are **reversibly moved** to `~/.lingonberry/archive/` (still searchable via FTS5, restorable verbatim with `--restore`), and bloated instruction files are replaced with a compact pointer.
4. Run `lingonberry self-config --apply` to wire the 5 lean MCP tools + optional `<1.5 KB` `UserPromptSubmit` brief hook cleanly (with `.bak` backups and `--remove` rollback). **Result:** client startup tokens plummet cleanly; benchmarked before/after.

### Stage 2 — Everyday Interactive Coding Session (Minimal Context)
1. You open Claude Code / Codex / OpenCode / Pi and ask a coding question.
2. On casual prompts (`"what port does nginx use?"`), `lb_brief` **abstains** (`0` tokens injected).
3. On domain tasks (`"fix flaky sqlite concurrency test"`), `lb_brief` injects **≤ 1.5 KB**: top 1–3 matching skills/commands/hooks + any relevant one-line past failure or shared Git memory note.
4. Only if needed does the agent call `lb_skill` (`action: read`) to pull that single skill’s body on demand.

### Stage 3 — Single & Parallel Delegation ("Applied, Not Drafted")
1. **Read-Only Audit / Second Opinion:** Primary agent calls `lb_run` or `lb_fanout` with `mode=inspect` (or `--read-only`). Prompts mentioning `"drop table"` or `"rm -rf"` in logs/queries pass cleanly under read-only sandbox confinement; workers stream findings back concisely.
2. **Code Change / Fix / Feature Wave:** Primary agent dispatches `lb_run` or `lb_fanout` across workers (`--worker`, `--model`, disjoint `path_globs`, `--gate test|build`).
   - Lingonberry spins isolated worktrees (carrying dirty edits if any, cloning `target/` / `node_modules` via APFS `cp -c` for speed), launches CLI workers with native JSONL streaming and strict skill isolation (`--no-skills` on `pi`, native `--sandbox` on `codex`).
   - If a worker produces 0 diff on an `apply` task, Lingonberry rejects/retries once rather than returning a polite essay.
   - Each worktree runs its gate (`cargo test` / `npm test` / `swift test`) *inside* the worktree.
3. **Automatic Clean Integration:** Green worktrees enter the FIFO merge queue (`git merge-tree --write-tree`), verify cleanly against `HEAD`, fast-forward/apply into the repo when clean, update shared plain-Git progress notes, and return a tight summary (`diff stat`, `gate: passed`, `merged`).

### Stage 4 — Live Supervision, Kill Switch & Deep Session Inspection
1. Open the **Lingonberry Menu Bar** (glanceable compact view) or pop out the **Dashboard / Control Center**.
2. **At a glance:** See live Caller → Router → Worker (`key_slot` / `model` / `mode`) → Elapsed/Heartbeat. Every active session shows streaming progress instead of sitting frozen for 120s.
3. **Kill Anything Cleanly:** Spot a looping, wrong-direction, or slow worker? Click **`[Kill]`** right on the session/worker row (or `lingonberry kill <run_id|pid>`). Lingonberry terminates the entire `-pgid` process tree (`SIGTERM → SIGKILL`), releases its key & path lease, preserves the worktree, and **retains 100% of streamed stdout/stderr + tool steps up to the kill**.
4. **Full Session Inspector & Worktree Decisions:** Click any row (`running`, `killed`, `failed`, `ready_to_apply`, `done`) to inspect:
   - Exact prompt + skills/brief injected (token count)
   - Full scrollable streamed log & tool-call timeline (no 14-line truncation)
   - Gate command, exit code & output
   - Worktree `git diff` + one-click **`[Apply Worktree]`**, **`[Re-run Gate]`**, **`[Discard]`**, or **`[Copy Full Session]`**.

---

## 6. All Possible Utilizations of Lingonberry Router

Beyond basic "route a prompt to a free key," here is every high-value way the platform can be utilized once reliable:

| # | Utilization Mode | How Users / Agents Use It | Core Mechanism Exploited |
|---|---|---|---|
| **1** | **Startup Context Slimmer & Cold Vault** | Run `lingonberry check . --apply` across projects to cut Claude/Codex/OpenCode boot context by 50–90% while keeping 300+ skills instantly searchable via `<1.5 KB` `lb_brief`. | `check.rs` + SQLite FTS5 cold archive + `lb_brief`/`lb_skill` |
| **2** | **Isolated Parallel Feature & Fix Swarm** | Break a multi-file task into 2–6 non-overlapping subtasks (`lb_fanout` with disjoint `path_globs`), run concurrent edits across fast workers (`pi:nim`, `codex`, `claude`) in APFS-warmed worktrees, gate each, and serially auto-merge green branches. | `SwarmCoordinator` path leases + `WorktreeHandle` + CoW cache + serial `merge_queue` |
| **3** | **Multi-Model Consensus Review / Audit** | Fan out the same PR diff or security question simultaneously to 3 distinct workers/models (e.g. `codex` + `pi:nim` + `pi:deepseek` in `inspect` mode) to catch blind spots without mutating code or leaking secrets. | `lb_fanout` `--worker`/`--model` + `--read-only` + key isolation |
| **4** | **Free-Tier Key Pool & Rate-Limit Router** | Pool multiple free/low-cost keys (NIM, Google, Groq, DeepSeek, local Ollama) in macOS Keychain behind `127.0.0.1:8799/v1`; auto-rotate on 429 cooldowns while hard-blocking metered paid keys unless `--approve` is explicit. | Keychain slots + `/v1/chat/completions` proxy + SQLite health/cooldowns + `allow_paid` guard |
| **5** | **Maker-Checker Repair & Test-Gated Builds** | Pair a fast cheap coder (e.g. Bolt / DeepSeek) with a deterministic gate (`cargo test`, `swift test`, `npm run build`, `gitleaks`) and bounded escalation to a frontier worker (`claude` / `codex` / `Ultra`) *only* when the gate actually fails. | `apply` mode + worktree gate + bounded maker-checker escalation |
| **6** | **Vendor-Neutral Git Shared Memory** | Maintain one canonical project memory in plain Git-tracked markdown/JSON files (decisions, architecture notes, recurring error fixes) indexed lazily so switching from Claude → Codex → OpenCode → Pi loses zero institutional knowledge. | `.lingonberry/memory/` in repo + `lb_brief` FTS5 indexing |
| **7** | **Live Process & Automation Watchdog** | Monitor all running AI workers alongside host OS `launchd`/cron jobs from the macOS menu bar, throttle spawns under RAM/APFS disk pressure, and kill runaway process trees cleanly with full post-mortem logs preserved. | `process-wrap` `-pgid` + `HostWatchdog` + `cron.rs` + SwiftUI menu bar |
| **8** | **Zero-Trust Secret & Sandbox Boundary** | Run untrusted experiments or third-party skills safely: child processes never see raw provider keys, `GITHUB_TOKEN`, `AWS_*`, or `~/.ssh`/`Keychains` (`proxy_token` only + Seatbelt/native sandbox + repo path confinement). | `proxy_token` loopback proxy + `sandbox.rs` / native `--sandbox` + env scrub |
| **9** | **Cost, Reliability & Token Telemetry Bench** | Measure exact tokens saved by lazy skill loading, 24h worker pass rates by error taxonomy (`401`, `404`, `empty_reasoning`, `stall`), and whether smaller models pass real build gates on a repo before scaling usage. | SQLite analytics + `doctor` 24h matrix + startup token benchmark |
| **10** | **Long-Running / Overnight Ticket Runner** *(Secondary, Post-Reliability)* | Queue bounded, spec-scoped maintenance tasks (dependency audits, test-coverage expansion, refactor sweeps) when the machine is idle under strict RAM/disk/budget caps. | `HostWatchdog` + gated worktrees + `ready_to_apply` owner review |

---

## 7. Phased Roadmap (Strict Order of Execution)

1. **Phase 1 — Reliability Gate (Acceptances 1–6 in `docs/STUDIO-HANDOFF.md`; Zero New Features First)**
   - Failing tests first → fixes for all 9 observed DB failure classes + `RunState::Unverified` + strict CLI/MCP `worker` & `model` enforcement + `read_only` destructive guard fix + `lean_pi_args` across all `pi` providers + native `codex` sandboxing + `doctor` 24h stats & live probes.
   - Pass `cargo test --locked` and **50/50 mixed smoke runs (≥48 pass, 100% errors classified)**.
2. **Phase 2 — Real Harness Loop, Kill/Observability & SwiftUI/CLI**
   - Add `process-wrap` (`-pgid` kill) + unified JSONL streaming log reader + worktree APFS CoW cache seeding & dirty-diff carryover + real serial `merge_queue` (`git commit` + `git merge-tree --write-tree` + gate re-verify + auto-apply/ready queue) + `apply` no-op guard.
   - Update CLI (`inspect`, `kill`, `apply`, `discard`) and `ui/macos-swift/` (`Unverified` badge, per-row `[Kill]`, Full Session Inspector + Diff/Apply controls) + `swift test`.
   - Optimize `core/Cargo.toml` (`edition = "2024"`, `[profile.release]` `lto = "thin"`, `strip = true`, `panic = "abort"`).
3. **Phase 3 — Context Engineering Closure & Quarantine Cleanup**
   - Expand `check.rs` cold archival to native agent definitions & commands; trim `cooked_prompt` bloat; standardize plain-Git shared memory; quarantine/disable noisy default background features (`hermes_auto_propose`, `auto_promote_dag`, `channels`); unify `evals/` on the Rust binary + measure client startup tokens with vs. without Lingonberry.
