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
| `init [--force] [--yes]` | Create config, starter harness, API token, and proxy setup |
| `brief "<task>" [--hook] [--rerank]` | Return `< 1.5 KB` top-3 matched skills/commands/hooks/loops/agents (or empty on abstain) |
| `doctor` | Read-only health check (`exit 1` if critical) |
| `discover` | Print discovered agents, keys, providers, and workers |
| `route "<prompt>"` | Compute routing receipt (dry-run) |
| `run "<prompt>"` | Execute verified task through router |
| `fanout "<p1>" "<p2>"` | Parallel dispatch across workers |
| `serve [addr]` | Start loopback HTTP server (`127.0.0.1:8799`) |
| `self-config [--apply \| --remove]` | Inspect, apply, or cleanly remove reversible MCP + optional hook wiring |
| `mcp` | Lean JSON-RPC 2.0 stdio MCP bridge (`5` tools) |

## Workers & Reranker
```
pi:nim         → NVIDIA NIM pool (plus optional nvidia/nemotron-3.5-rerank-1b close-tie reranker)
pi:google      → gemini-2.5-flash / gemini-2.5-pro / gemini-4-neon
pi:deepseek    → deepseek-chat / deepseek-v4-flash / deepseek-reasoner
pi:groq        → llama-3.3-70b-versatile / llama-3.1-8b-instant
pi:openrouter  → openrouter/auto (metered_paid, requires --approve)
claude, codex, opencode, kilo, omp  → Local CLIs (own auth)
```

## Lean MCP Surface (5 Tools)
Configure once (or via **Setup → Self-Config**):
```json
{"mcpServers":{"lingonberry":{"command":"lingonberry-core","args":["mcp"]}}}
```
Exposes only 5 compact tools to keep agent context tiny:
- `lb_brief`: Compact `< 1.5 KB` ranked index of top-3 matching assets + failure hints
- `lb_skill`: Lazy-load full markdown body of a single skill/command/loop on demand
- `lb_run`: Execute one task through an isolated worker/worktree/gate
- `lb_fanout`: Parallel dispatch across independent branches
- `lb_status`: Compact worker readiness, running sessions, and cooldown state

## Configuration & Evals
- State directory: `~/.lingonberry/` (override via `LINGONBERRY_HOME`)
- API token: `~/.lingonberry/api.token` (`0600`)
- Keychain service: `lingonberry-router` (`kc:<provider>:<label>`)
- Selection evals: `bash evals/run_promptfoo.sh` (`evals/fts_eval.py` + `evals/promptfooconfig.yaml`)

## Development
```bash
cd core && cargo test --locked && cargo build --release --locked
cd ../ui/macos-swift && swift test && swift build -c release
python3 evals/fts_eval.py
```