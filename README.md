<div align="center">

# Lingonberry Router

**A lightweight, standalone macOS router and context-lean asset selector for coding agents.**  
Keep session prompts tiny (`< 1.5 KB` compact brief, lazy skill loading, 5 MCP tools), route cleanly across local CLIs and free/local model pools, isolate edits in git worktrees with real verification gates, and monitor everything from a native SwiftUI menu bar app & dashboard window.

[Install (macOS)](#install-macos) · [Lean Context & Reliable Selection](#lean-context--reliable-selection) · [Workers & Reranker](#workers--reranker) · [CLI & HTTP API](#cli--http-api) · [Evals](#evals)

![Rust](https://img.shields.io/badge/core-Rust-orange)
![macOS](https://img.shields.io/badge/UI-SwiftUI%20MenuBar-blue)
![Local only](https://img.shields.io/badge/network-loopback%20%2B%20bearer%20token-green)

</div>

---

## Why

| Without Lingonberry Router | With Lingonberry Router |
|---|---|
| Dozens of skills, commands, and prompts bloat every session's system context | `lb_brief` / `UserPromptSubmit` hook injects `< 1.5 KB` (top-3 hits + failure hints); `lb_skill` lazy-loads full markdown only when chosen |
| 15+ verbose MCP tool schemas crowd agent context windows | Only 5 compact MCP tools (`lb_brief`, `lb_skill`, `lb_run`, `lb_fanout`, `lb_status`) |
| Ambiguous skill triggers fire on casual chatter (`"what time is it?"`) | Strict BM25/synonym/alias matching with score-floor abstention (`0/12` false positives on evals) + optional `nvidia/nemotron-3.5-rerank-1b` tie-breaker |
| Raw API keys scattered in agent config files or plaintext scripts | Keys live in macOS Keychain (`kc:<provider>:<label>`) behind an authenticated `/v1/chat/completions` proxy |
| Unverified edits pollute `main` | `--worktree` isolates changes in a real `git worktree` and `--gate` enforces `test`, `build`, or `gitleaks` checks |

---

## Install (macOS)

### Option A — DMG / App Bundle (Zero Self-Config Required)

Build `Lingonberry Router.app` (with `lingonberry-core` bundled inside `Contents/MacOS/`) and create a drag-and-drop `.dmg`:

```sh
./scripts/build_mac_app.sh --install --dmg
open "/Applications/Lingonberry Router.app"
```

Or install via clean bootstrap script:

```sh
./scripts/install_mac.sh
```

On first launch, `Lingonberry Router.app` automatically initializes `~/.lingonberry`, generates a `0600` bearer token, starts `lingonberry-core serve` in the background, and lets you configure keys, Launch at Login, or optional MCP/hook wiring directly from **Setup** (or pop out the full resizable **Dashboard** window).

### Option B — Homebrew Cask

```sh
brew install --cask ./packaging/LingonberryBar.rb
```

### Option C — Manual CLI

```sh
cd core
cargo test --locked
cargo install --path . --locked
lingonberry-core init --yes
lingonberry-core doctor
```

*(Optionally run `lingonberry-core self-config --apply` to wire MCP + `UserPromptSubmit` hook cleanly into detected agents, or `lingonberry-core self-config --remove` at any time to reverse it.)*

---

## Lean Context & Reliable Selection

1. **Unified Asset Index (`~/.lingonberry/router.db`)**: Indexes skills, commands, hooks, loops, and subagent definitions (`kind`, `aliases`, `invocation`, `gate`) across `~/.lingonberry/harness/skills`, `~/.agent-skills`, and tool-specific directories.
2. **Ultra-Compact Brief (`< 1.5 KB`)**: `lingonberry-core brief "<task>"` (HTTP `GET /api/brief`, MCP `lb_brief`) returns at most 3 high-confidence matches plus up to 2 concise post-mortem failure hints—never dumping full `SKILL.md` bodies upfront.
3. **Abstention Floor**: Casual greetings, math, or off-topic chat fall below the relevance floor and return zero hits (`hits: []`), keeping trivial turns fast and noise-free.
4. **Optional Close-Tie Reranker**: Pass `--rerank` (or toggle in **Setup → Vaults**) when a NIM key is configured to call `nvidia/nemotron-3.5-rerank-1b` (`<= 800 ms` timeout) exclusively on close-scoring candidates.

---

## Workers & Reranker

| Worker | Backend | Default / Notable Models |
|---|---|---|
| `pi:nim` | NVIDIA NIM pool | `nvidia/nemotron-3-ultra-550b-a55b`, `nvidia/nemotron-3.5-super-vl-120b-a12b`, `nvidia/nemotron-3.5-bolt-e4b`, `nvidia/nemotron-3.5-rerank-1b` |
| `pi:google` | Google AI Studio | `gemini-2.5-flash`, `gemini-2.5-pro`, `gemini-4-neon` |
| `pi:deepseek` | DeepSeek | `deepseek-chat`, `deepseek-v4-flash`, `deepseek-reasoner` |
| `pi:groq` | Groq | `llama-3.3-70b-versatile`, `llama-3.1-8b-instant` |
| `pi:openrouter` | OpenRouter | `openrouter/auto` (`metered_paid`, requires `--approve`) |
| `claude`, `codex`, `opencode`, `kilo`, `omp` | Local CLI agents | Own auth; can use Lingonberry cleanly via MCP `lb_*` tools or native tools |

---

## CLI & HTTP API

State lives in `~/.lingonberry` (override via `$LINGONBERRY_HOME`). `127.0.0.1:8799` requires `Authorization: Bearer <token>` from `~/.lingonberry/api.token` on all `/api/*`, `/snapshot`, and `/v1/*` routes (`GET /health` and `GET /version` remain unauthenticated probes).

| CLI Command | Purpose |
|---|---|
| `init [--force] [--yes]` | Initialize `~/.lingonberry`, starter harness, `api.token`, and proxy setup |
| `brief "<task>" [--hook] [--rerank]` | Top-3 ranked assets + failure hints capped under `1500` bytes |
| `doctor` | Readiness & health JSON report (`exit 1` on critical issues) |
| `discover` | List detected agents, redacted key slots, providers, and workers |
| `route "<prompt>" [--worktree] [--approve]` | Dry-run routing decision with receipt |
| `run "<prompt>" [--worker <id>] [--gate <cmd>] [--worktree] [--read-only] [--approve]` | Execute one verified run |
| `fanout "<p1>" "<p2>" [--approve]` | Parallel worker dispatch |
| `serve [127.0.0.1:8799]` | Authenticated loopback HTTP daemon |
| `self-config [--apply \| --remove]` | Inspect, apply, or reverse MCP + `UserPromptSubmit` hook wiring |
| `mcp` | Lean 5-tool JSON-RPC 2.0 stdio MCP server |

---

## Evals

Verify asset-selection precision, false-positive abstention, and `< 1.5 KB` payload budgets locally or via `promptfoo`:

```sh
python3 evals/fts_eval.py
# Or run full promptfoo evaluation suite (uses evals/promptfooconfig.yaml):
bash evals/run_promptfoo.sh
```

`evals/lingonberry_cli_provider.py` lets `promptfoo` evaluate the live compiled `lingonberry-core brief [--rerank]` binary directly on macOS.

---

## Development

```sh
./scripts/check.sh
```

Covers Rust `core/` tests & build, SwiftUI `ui/macos-swift/` XCTest & release build, selection evals, web checks, and `gitleaks` secret scan.
