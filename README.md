<div align="center">

# Lingonberry Router

**A lightweight, standalone macOS pre-flight context auditor, `< 1.5 KB` skill selector, and reasoning router for coding agents.**  
Run `lingonberry check .` before starting a task to spot bloated always-loaded prompt files, detect stale or duplicate skills, archive unused skills reversibly to a cold FTS5 vault, and deliver `< 1.5 KB` task briefs from a native SwiftUI menu bar app.

[Install (macOS)](#install-macos) · [Pre-Flight Check (`lingonberry check`)](#pre-flight-check) · [Lean Selection](#lean-context--reliable-selection) · [Workers & Reranker](#workers--reranker) · [CLI & HTTP API](#cli--http-api) · [Evals](#evals)

![Rust](https://img.shields.io/badge/core-Rust-orange)
![macOS](https://img.shields.io/badge/UI-SwiftUI%20MenuBar-blue)
![Local only](https://img.shields.io/badge/network-loopback%20%2B%20bearer%20token-green)

</div>

---

## Why

| Without Lingonberry Router | With Lingonberry Router |
|---|---|
| `AGENTS.md`, `CLAUDE.md`, and dormant skills bloat every session's system context | `lingonberry check .` audits prompt weight, flags unused/duplicate skills, and archives stale skills cleanly to `~/.lingonberry/archive/skills/` (cold vault, FTS5-searchable, 100% restorable) |
| Full `SKILL.md` bodies load blindly regardless of task | `lb_brief` / `UserPromptSubmit` hook injects `< 1.5 KB` (top-3 hits + failure hints); `lb_skill` lazy-loads full markdown only when chosen |
| 15+ verbose MCP tool schemas crowd agent context windows | Only 5 compact MCP tools (`lb_brief`, `lb_skill`, `lb_run`, `lb_fanout`, `lb_status`) |
| Ambiguous skill triggers fire on casual chatter (`"what time is it?"`) | Strict BM25/synonym/alias matching with score-floor abstention (`0/12` false positives on evals) + optional `nvidia/nemotron-3.5-rerank-1b` tie-breaker |
| Raw API keys scattered in agent config files or plaintext scripts | Keys live in macOS Keychain (`kc:<provider>:<label>`) behind an authenticated `/v1/chat/completions` proxy |
| Unverified edits pollute `main` | `--worktree` isolates changes in a real `git worktree` and `--gate` enforces `test`, `build`, or `gitleaks` checks |

---

## Install (macOS)

Lingonberry Router is distributed cleanly as an ad-hoc signed standalone macOS app (no Apple Developer ID required).

### One command (install or upgrade)

```sh
curl -fsSL https://github.com/brusnyak/lingonberry-router/releases/latest/download/get.sh | bash -s -- --wire
```

It verifies the DMG checksum and bundle signature, installs the app, and with
`--wire` adds the MCP tools and brief hook to Claude, Codex and OpenCode
(undo with `lingonberry-core self-config --remove`). Leave out `--wire` to skip that.

### Install or update from a verified DMG

Download `Lingonberry-Router.dmg` and `SHA256SUMS.txt` from
[GitHub Releases](https://github.com/brusnyak/lingonberry-router/releases/latest).
Verify the checksum before opening the image:

```sh
shasum -a 256 -c SHA256SUMS.txt
open Lingonberry-Router.dmg
bash "/Volumes/Lingonberry Router/Lingonberry Router.app/Contents/Resources/install_app.sh"
```

Use the same command for the next version. No uninstall or state reset is needed.
The bundled installer validates the signature, stops the identified old daemon,
replaces the app, and migrates legacy CLI executables to stable links into the
bundle. Existing agent configurations using `~/.cargo/bin/lingonberry-core` keep
working. Restart existing MCP sessions to load the updated tools.

Previous executables are retained under
`~/Library/Application Support/Lingonberry Router/backups/`. A failed replacement
restores them. `~/.lingonberry` and Keychain are preserved. The app records its
source revision and CPU architecture in `Contents/Resources/build-info.json`.
Ad-hoc signing is not notarization; approve a downloaded app in macOS Privacy &
Security if requested. The DMG targets the architecture recorded in its metadata.

### Build and update from source

From the desired, CI-passing checkout:

```sh
./scripts/install_mac.sh
```

This runs Rust and Swift tests, builds a matching app/core, and uses the same
transactional installer. To install a previously built app without rebuilding:

```sh
./scripts/install_mac.sh --app "/path/to/Lingonberry Router.app"
```

Packaging only: `./scripts/build_mac_app.sh --dmg`. CI exercises the installer
transaction and builds/verifies the actual app and DMG. Release publication
requires successful main CI for the exact tagged commit.

On first launch, `Lingonberry Router.app` automatically initializes `~/.lingonberry`, generates a `0600` bearer token, starts `lingonberry-core serve` in the background, and lets you configure keys, Launch at Login, Context Hygiene (`check`), or optional MCP/hook wiring directly from **Setup** (or pop out the full resizable **Dashboard** window).

---

## Pre-Flight Check (`lingonberry check`)

Give any coding agent one pre-flight command before it starts reading files or writing code:

```sh
lingonberry check . "fix flaky sqlite concurrency test"
```

What `lingonberry check` does in milliseconds:
1. **Prompt Bloat Audit**: Scans workspace & global always-loaded files (`AGENTS.md`, `CLAUDE.md`, `.cursorrules`, `.windsurfrules`, `.github/copilot-instructions.md`) and flags files over `4 KB`.
2. **Skill Usage & Staleness**: Cross-references `~/.lingonberry/router.db` FTS5 catalog with real `suggested` vs `read` telemetry to flag `stale_unused` (e.g. 0 reads in 30d or suggested repeatedly with 0 reads), `duplicate_trigger` across vaults, and `oversized` skills (`> 1000` tokens).
3. **Reversible Cold-Vault Unbloating**: Suggests archiving unused skills on explicit owner approval — never silently deleting:
   ```sh
   lingonberry check --apply --archive legacy-deploy-playbook
   # Or archive all stale/duplicate candidates:
   lingonberry check --apply --all-stale
   # Restore any archived skill verbatim anytime (stays FTS5-searchable while archived):
   lingonberry check --restore legacy-deploy-playbook
   ```
4. **Compact `< 1.5 KB` Brief**: Embeds up to 3 ranked skills/commands/hooks/loops for the requested task (or abstains cleanly).

### Unbloat `CLAUDE.md` & Clean Install on macOS

To minimize initial session context before testing locally on your Mac:

1. Trim global `~/.claude/CLAUDE.md` and project `CLAUDE.md` to `< 1 KB` of non-discoverable rules, moving project workflows into cold skills/docs indexed by Lingonberry.
2. Pull the clean branch on macOS and install/upgrade from source in one step:
   ```sh
   ./scripts/install_mac.sh
   ```
3. Audit always-loaded prompt bloat and archive stale skills into Lingonberry's cold vault:
   ```sh
   lingonberry check .
   lingonberry check --apply --all-stale
   lingonberry doctor
   ```

---

## Lean Context & Reliable Selection

1. **Unified Asset Index (`~/.lingonberry/router.db`)**: Indexes skills, commands, hooks, loops, subagents, and cold-archived entries (`kind`, `aliases`, `invocation`, `gate`) across `~/.lingonberry/harness/skills`, `~/.lingonberry/archive/skills`, `~/.agent-skills`, and tool-specific directories.
2. **Ultra-Compact Brief (`< 1.5 KB`)**: `lingonberry brief "<task>"` (HTTP `GET /api/brief`, MCP `lb_brief`) returns at most 3 high-confidence matches plus up to 2 concise post-mortem failure hints—never dumping full `SKILL.md` bodies upfront.
3. **Abstention Floor**: Casual greetings, math, or off-topic chat fall below the relevance floor and return zero hits (`hits: []`), keeping trivial turns fast and noise-free.
4. **Optional Close-Tie Reranker**: Pass `--rerank` (or toggle in **Setup → Vaults**) when a NIM key is configured to call `nvidia/nemotron-3.5-rerank-1b` (`<= 800 ms` timeout) exclusively on close-scoring candidates.

---

## Workers & Reranker

| Worker | Backend | Default / Supported Models |
|---|---|---|
| `pi:nim` | NVIDIA NIM pool | `nvidia/nemotron-3.5-super-vl-120b-a12b`, `nvidia/nemotron-3-ultra-550b-a55b`, `nvidia/nemotron-3.5-bolt-e4b`, `nvidia/nemotron-3.5-rerank-1b` |
| `pi:google` | Google AI Studio | `gemini-2.5-flash`, `gemini-2.5-pro` |
| `pi:deepseek` | DeepSeek | `deepseek-chat`, `deepseek-reasoner` |
| `pi:groq` | Groq | `llama-3.3-70b-versatile`, `llama-3.1-8b-instant` |
| `pi:openrouter` | OpenRouter | `openrouter/auto` (`metered_paid`, requires `--approve`) |
| `claude`, `codex`, `opencode`, `kilo`, `omp` | Local CLI agents | Own auth; use Lingonberry via `lingonberry check .` or MCP `lb_*` tools |

---

## CLI & HTTP API

State lives in `~/.lingonberry` (override via `$LINGONBERRY_HOME`). Both `lingonberry` and `lingonberry-core` invoke the same single Rust binary. `127.0.0.1:8799` requires `Authorization: Bearer <token>` from `~/.lingonberry/api.token` on all `/api/*`, `/snapshot`, and `/v1/*` routes (`GET /health` and `GET /version` remain unauthenticated probes).

| CLI Command | Purpose |
|---|---|
| `check [path] [task] [--apply --archive ...] [--restore <name>] [--json]` | Audit prompt bloat & unused skills, apply cold-vault archival on approval, or embed `< 1.5 KB` brief |
| `init [--force] [--yes]` | Initialize `~/.lingonberry`, starter harness, `api.token`, and proxy setup |
| `brief "<task>" [--hook] [--rerank]` | Top-3 ranked assets + failure hints capped under `1500` bytes |
| `doctor [--strict] [--cwd <path>]` | Readiness, 24h per-worker success rate, and worker reachability check (`exit 1` when configured workers cannot answer) |
| `discover` | List detected agents, redacted key slots, providers, and workers |
| `route "<prompt>" [--worktree] [--read-only] [--approve]` | Dry-run routing decision with receipt |
| `run "<prompt>" [--worker <id>] [--model <id>] [--gate <cmd>] [--worktree] [--read-only] [--approve]` | Execute one run (`done` requires passing gate; ungated completion records `unverified`) |
| `fanout "<p1>" "<p2>" [--worker <id>] [--model <id>] [--gate <cmd>] [--worktree] [--read-only] [--approve]` | Parallel worker dispatch (honors explicit `--worker`/`--model` or rejects mismatch) |
| `inspect <run-id>` | Print full session trace, streamed log tail, and worktree diff/changed files |
| `kill <run-id \| pid>` | Terminate an active run and its child process group (`state = killed`) |
| `serve [127.0.0.1:8799]` | Authenticated loopback HTTP daemon (`/api/runs/:id/log`, `/apply`, `/discard`, `/api/kill/:pid`, `/api/doctor`, `/api/check`) |
| `self-config [--apply \| --remove]` | Inspect, apply, or reverse MCP + `UserPromptSubmit` hook wiring |
| `mcp` | Lean 5-tool JSON-RPC 2.0 stdio MCP server (`lb_brief`, `lb_skill`, `lb_run`, `lb_fanout`, `lb_status`) |

---

### Execution Guarantees, Sandboxing & Timeouts

- **Verified vs. Unverified**: A run is marked `done` **only** when a verification gate runs and passes (`--gate test|build|gitleaks|<cmd>`). Runs completing without a gate are recorded as `unverified`. User-terminated runs record `killed`.
- **Strict Explicit Routing**: Passing `--worker` or `--model` (CLI `run`/`fanout`, MCP `lb_run`/`lb_fanout`, or `/v1/chat/completions`) pins the target strictly and returns an explicit error instead of silently falling back to another provider.
- **Destructive-Word Guard**: AST/context-aware destructive detection catches real dangerous operations while allowing read-only prompts (`--read-only` or inspection queries) that merely mention such terms.
- **Reference Attachments**: Attach untrusted read-only reference files cleanly on local workers:
  ```bash
  lingonberry-core run "Summarize the attached reference" --worker codex --read-only \
    --reference-file ./notes.txt
  ```
  `--reference-file` is repeatable (8 files, 64 KiB encoded total), requires `--read-only` and Seatbelt/Bubblewrap isolation, and is rejected on write runs or `/` working directories.
- **Deadlines & Progress**: `run --execution-timeout-s 1800` or MCP/HTTP `execution_timeout_s: 1800` overrides `cli_timeout_s` (default `300s`). All values are clamped to **5–3600 seconds**. This hard wall-clock budget includes verification; output or file changes cannot extend it. Expiry is `execution_timeout`, distinct from watchdog failures `stall_timeout`/`stall_dead_pid`. Stdout/stderr chunks and actual tracked/unignored worktree file content changes update logs and `last_activity_at`; rewriting unchanged content does not count. Incomplete output tokens wait for whitespace/EOF before being logged, preserving redaction across chunk boundaries; activity still advances on every read.
- **Async submission**: With `lingonberry-core serve` already running, `lingonberry-core run "implement the change" --worker codex --worktree --gate test --execution-timeout-s 1800 --submit` authenticates to the configured loopback daemon, prints only the run ID, and exits. The daemon owns execution and must remain running. Poll `lingonberry-core inspect <run-id>` using the same `LINGONBERRY_HOME`; inspect reports `run.state`, logs, and worktree changes. Submission success means accepted, not verified completion. No daemon means an error, with no local execution fallback. `--reference-file` is unsupported with `--submit`. MCP `lb_run` with `wait_ms: 0` returns `ok: true`, `status: running` while pending; the MCP server must remain running.

## Evals

Verify asset-selection precision, false-positive abstention, and `< 1.5 KB` payload budgets locally or via `promptfoo`:

```sh
python3 evals/fts_eval.py
# Or run full promptfoo evaluation suite (uses evals/promptfooconfig.yaml):
bash evals/run_promptfoo.sh
```

---

## Development

```sh
./scripts/check.sh
```

Covers Rust `core/` tests & build, SwiftUI `ui/macos-swift/` XCTest & release build, selection evals, web checks, and `gitleaks` secret scan.
