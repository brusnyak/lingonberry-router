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
| `route "<prompt>" [--read-only]` | Compute routing receipt (dry-run) |
| `run "<prompt>" [--worker] [--model] [--gate]` | Execute task (`done` requires passing gate; ungated finishes as `unverified`) |
| `fanout "<p1>" "<p2>" [--worker] [--model]` | Parallel dispatch honoring explicit `--worker`/`--model` |
| `inspect <run-id>` / `kill <id\|pid>` | Inspect full logs/diff or terminate active run (`killed`) |
| `serve [addr]` | Loopback HTTP daemon (`127.0.0.1:8799`, bearer-protected `/api/*`) |
| `self-config [--apply \| --remove]` | Inspect, apply, or remove reversible MCP + hook wiring |
| `mcp` | Lean JSON-RPC 2.0 stdio MCP bridge (`5` tools) |

## Workers & Reranker
```
pi:nim         → NVIDIA NIM pool (+ optional nvidia/nemotron-3.5-rerank-1b reranker)
pi:google      → gemini-2.5-flash / gemini-2.5-pro
pi:deepseek    → deepseek-chat / deepseek-reasoner
pi:groq        → llama-3.3-70b-versatile / llama-3.1-8b-instant
pi:openrouter  → openrouter/auto (metered_paid, requires --approve)
claude, codex, opencode, kilo, omp  → Local CLIs (own auth)
```

## Lean MCP Surface (5 Tools)
Configure once (or via **Setup → Self-Config**):
```json
{"mcpServers":{"lingonberry":{"command":"lingonberry-core","args":["mcp"]}}}
```
Exposes 5 compact tools (`lb_brief`, `lb_skill`, `lb_run`, `lb_fanout`, `lb_status`) to keep agent context tiny while enforcing strict worker/model routing, gates, worktrees, and budget guards.

## Configuration & Evals
- State: `~/.lingonberry/` (`LINGONBERRY_HOME`), token `~/.lingonberry/api.token` (`0600`), Keychain `lingonberry-router`
- Selection evals: `python3 evals/fts_eval.py` or `bash evals/run_promptfoo.sh`

## Development
```bash
./scripts/check.sh
```