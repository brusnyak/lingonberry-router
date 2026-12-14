<div align="center">

# Lingonberry Router

**A lightweight, standalone macOS pre-flight context auditor, `< 1.5 KB` skill selector, and reasoning router for coding agents.**  
Run `lingonberry check .` before starting a task to spot bloated always-loaded prompt files, detect stale or duplicate skills, archive unused skills reversibly to a cold FTS5 vault, and deliver `< 1.5 KB` task briefs from a native SwiftUI menu bar app.

[Website](https://lingonberry-router.vercel.app) · [Install (macOS)](#install-macos) · [Pre-Flight Check (`lingonberry check`)](#pre-flight-check) · [Lean Selection](#lean-context--reliable-selection) · [Workers & Reranker](#workers--reranker) · [CLI & HTTP API](#cli--http-api) · [Evals](#evals)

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

Website and download: **<https://lingonberry-router.vercel.app>**

Download the macOS app from the website or [GitHub Releases](https://github.com/brusnyak/lingonberry-router/releases/latest).

1. Download and open `Lingonberry-Router.dmg` for your Mac's architecture.
2. Drag `Lingonberry Router.app` into **Applications**.
3. Open the app from **Applications**. The app starts its bundled core; terminal setup and developer tools are not required.

The app is ad-hoc signed, not notarized. macOS may require approval in **System Settings → Privacy & Security**. The website preview is a demonstration; it cannot install the app or verify your local state. Release checksums are available alongside the DMG.

### Update the app

Quit Lingonberry Router, open the new DMG, drag the app into Applications and choose **Replace**, then open it again. Keep `~/.lingonberry` and Keychain entries. Back up your data and the previous app before updating: Finder replacement does not provide automatic rollback. Restart existing agent MCP sessions after updating.

### Optional developer CLI installer

For developers who need CLI links or existing agent wiring, the release also includes a shell installer. This is separate from the app-only installation above:

```sh
curl -fsSL https://github.com/brusnyak/lingonberry-router/releases/latest/download/get.sh | bash -s -- --wire
```

This path verifies the DMG checksum and bundle signature, installs the app, and with `--wire` adds MCP tools and a brief hook to supported clients. Leave out `--wire` to skip wiring. The script keeps executable backups and attempts rollback on replacement failure; those safeguards apply to this installer, not a Finder copy. It preserves `~/.lingonberry` and Keychain.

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

**Update from the menu bar.** Once an app with the button is installed, click **Update** in the
popover header. It builds the local source tree (`$LINGONBERRY_SOURCE`, else
`~/.lingonberry/source_root`, else `~/Developer/lingonberry-router`) into a staging directory with
`./scripts/build_mac_app.sh --stage-only DIR`, then installs it with `scripts/install_app.sh`
(verify, backup of the previous app, atomic swap, health check, rollback). It runs detached,
because the app restarts; the log is `~/Library/Logs/Lingonberry-install.log`. The same flow runs
from a terminal with `./scripts/install_rebuilt.sh`. It does not run the test suites (use
`install_mac.sh` for that) and needs a toolchain with the Xcode license accepted.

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
2. **Skill Usage & Staleness**: Cross-references `~/.lingonberry/router.db` FTS5 catalog with `suggested` (skill appeared in a brief) vs `read` (skill body loaded via `lb_skill`) event counts to flag `stale_unused` (e.g. 0 reads in 30d or suggested repeatedly with 0 reads), `duplicate_trigger` across vaults, and `oversized` skills (`> 1000` tokens). Telemetry records suggestion and read events only; it does not verify the agent followed the skill's instructions.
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
4. **Optional Outbound Reranker**: Selection is local-only by default, including existing configurations with `rerank_enabled=true`. Pass `--rerank` (MCP/HTTP: `rerank=true`) only after approving this task and candidate metadata for NVIDIA NIM. The explicit request sends them to `nvidia/nemotron-3.5-rerank-1b` with a 2-second timeout; failures retain lexical order. The legacy Setup toggle alone does not authorize outbound calls.
5. **Opt-in Model-Based Selection (`smart_select`)**: Set `smart_select = true` in the router config (`~/.lingonberry/config.toml`) to let NVIDIA NIM models choose skills in `brief` (word search + NIM embeddings shortlist, one model call decides whether a playbook is needed and which one). Off by default (`false`): enabling it sends the task text and asset descriptions to NVIDIA NIM, so they leave the machine. Any failure falls back to word search. Enable only after opting in to that data leaving the machine.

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

### Run any agent: pinning and `custom_agents`

Nothing is hard-coded to a vendor. Three ways to run something through the router:

1. **Pin a built-in agent by id.** Agents listed in `excluded_agents` (default `claude`, `cline`) are never
   chosen automatically, but `worker=claude` (optionally with `model=claude-opus-5-5`) runs them. `claude`
   uses your setup-token from fnox (`CLAUDE_CODE_OAUTH_TOKEN`), passed only to that worker.
2. **Define your own agent in `~/.lingonberry/config.json`.** Any command-line tool that takes a prompt:
   ```json
   "custom_agents": [
     {"id": "aider", "bin": "aider", "args": ["--message", "{prompt}", "--yes"],
      "model_args": ["--model", "{model}"], "read_only_args": ["--dry-run"],
      "write_access": true, "cost_tier": "local", "pin_only": true}
   ]
   ```
   `{prompt}`, `{model}` and `{cwd}` are substituted; if no `{prompt}` appears the prompt is appended.
   `pin_only` (default `true`) means it only runs when you name it (`worker=aider`); set `false` to let
   automatic routing use it. A missing executable is skipped, and an id never shadows a built-in agent.
3. **Add an OpenAI-compatible provider.** `POST /api/keys/add` with `provider`, `api_key`, `base_url` and
   `model` creates a `pi:<provider>` worker (a CLI form is still to do, see `docs/STUDIO-NEXT.md`).

### Rotating provider keys: `keys refresh`

```sh
lingonberry-core keys refresh --dry-run   # slot names and changed/unchanged only, never a value
lingonberry-core keys refresh             # re-sync from fnox/env, back up, write atomically (0600)
```
It updates the Keychain slots and the stores other agents read (for example the kilo store), compares
SHA-256 digests in memory, skips unchanged slots and clears cooldowns afterwards. `POST /api/keys/refresh`
does the same for the menu bar.

### Discovery by other agents

`GET /.well-known/mcp` (no token) returns the tool catalog and where the bearer token lives, so an MCP
client such as Nina can find the router without hand-written config. The listener stays on loopback;
remote clients reach it through an SSH tunnel or run the router on the same host.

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

Worktree gates reuse installed dependencies from the base checkout: `node_modules` is linked beside each `package.json` at the repository root and through three directory levels (without traversing dependency directories or symlinked directories), and a root `.venv` is linked when available. Gate processes use the base checkout's Cargo target directory (`target` for a root crate, `core/target` for a crate in `core/`; other layouts use `~/.lingonberry/cache/cargo-target/<repo-hash>`) and activate its Python environment with `VIRTUAL_ENV` and `PATH`. Existing worktree dependencies are preserved; `node_modules` and `.venv` paths are explicitly excluded from review and applied patches, even if staged by a worker.

- **Verified vs. Unverified**: A run is marked `done` **only** when a verification gate runs and passes (`--gate test|build|gitleaks|<cmd>`). Runs completing without a gate are recorded as `unverified`. User-terminated runs record `killed`.
- **Strict Explicit Routing**: Passing `--worker` or `--model` (CLI `run`/`fanout`, MCP `lb_run`/`lb_fanout`, or `/v1/chat/completions`) pins the target strictly and returns an explicit error instead of silently falling back to another provider.
- **Destructive-Action Guard**: dispatch does not refuse a task because its text mentions words like `delete` or `rm -rf`. After a worktree run, a diff review holds the patch for approval (`needs_approval`, worktree and patch kept) when it deletes tracked files, touches protected files or CI configuration, adds `DROP`/`TRUNCATE` to a migration, adds a symlink that leaves the repo, or the worker transcript has a line containing `rm -r`, `git push`, `curl|sh` or `dd if=` (`core/src/harness.rs`). These are plain text matches, not parsing: a transcript that only quotes such a command is held too. Chat-channel prompts containing `rm -rf`, `drop table`, `delete `, `deploy`, `force push`, `--paid` or `--approve` need explicit approval (substring match, `core/src/channels.rs`).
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
