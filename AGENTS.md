# Lingonberry Router — Agent Instructions

## Project Overview
**Lingonberry Router** — One local reasoning router for coding agents and free/local model pools on macOS.
- Core: Rust (`core/`), static binary `lingonberry-core`
- Active macOS UI: SwiftUI Menu Bar (`ui/macos-swift/` → `LingonberryBar.app`, built via `./scripts/build_mac_app.sh --install`; note `tray/` is legacy Tauri and archived)
- Port: 8799 (loopback only, bearer token auth)
- Database: SQLite WAL (`~/.lingonberry/router.db`)
- Secrets: macOS Keychain + fnox

## Quick Start
```bash
cd ~/Developer/lingonberry-router/core
./target/release/lingonberry-core serve          # Start HTTP API on 127.0.0.1:8799
./target/release/lingonberry-core discover       # List workers
./target/release/lingonberry-core run "<prompt>" --worker pi:nim --model nvidia/nemotron-3-ultra-550b-a55b
```

## Key Commands
| Command | Purpose |
|---------|---------|
| `init [--force] [--yes]` | Create config, mini-harness, API token, configure pi proxy |
| `doctor` | Read-only health check (exit 1 if critical) |
| `discover` | Print discovered agents, keys, providers, workers |
| `route "<prompt>"` | Compute routing receipt (dry-run) |
| `run "<prompt>"` | Execute task through router |
| `fanout "<p1>" "<p2>"` | Parallel dispatch across workers |
| `serve [addr]` | Start loopback HTTP server |
| `self-config [--apply]` | Inspect/apply global skill pointers |
| `mcp` | JSON-RPC 2.0 stdio MCP bridge |

## Workers (Auto-Discovered)
```
pi:nim         → NVIDIA NIM pool, model via --model flag
pi:google      → gemini-2.5-flash / gemini-2.5-pro / gemini-4-neon
pi:deepseek    → deepseek-chat / deepseek-v4-flash / deepseek-reasoner
pi:groq        → llama-3.3-70b-versatile / llama-3.1-8b-instant
pi:openrouter  → openrouter/auto (metered_paid, needs --approve)
claude, codex, opencode, kilo, omp  → Local CLIs (own auth)
```

## Recommended Orchestrator → Fast/Cheap Executor Pairs
- **Orchestrator** (planning, decomposition, spec verification): `claude`, `pi:google --model gemini-4-neon` (or `gemini-2.5-pro`), or `pi:nim --model nvidia/nemotron-3-ultra-550b-a55b`
- **Executors** (parallel fanout / DAG branches with disjoint `path_globs` + gate checks): `pi:deepseek --model deepseek-v4-flash`, `pi:nim --model nvidia/nemotron-3.5-bolt-e4b`, `pi:nim --model nvidia/nemotron-3.5-super-vl-120b-a12b`, or `pi:groq`

## Task Classes (Auto-Detected, Maps to Skill + Gate)
- `engineering_build` → skill: architecture-first-build, gate: build
- `debug_fix` → skill: systematic-debugging, gate: test
- `security_audit` → skill: secure-review-constitution, gate: gitleaks
- `research_plan` → skill: deep-retrieval-brief, gate: none
- Default → `general_synthesis`

## Orchestration Primitives
- **fanout**: Parallel dispatch across N keys (pass `--model` to send every prompt to the NIM pool; without it, tasks rotate across all workers)
- **worktree**: Git isolation per run (`--worktree`)
- **gates**: Verification (`--gate test|build|gitleaks|custom`)
- **receipts**: Cryptographic routing audit trail
- **overnight**: Approved unattended runs
- **swarm**: 50-agent coordination (semaphore + file leases)

## MCP Integration
```json
{"mcpServers":{"lingonberry-router":{"command":"lingonberry-core","args":["mcp"]}}}
```
Exposes: `lingonberry_route`, `lingonberry_discover`, `lingonberry_snapshot`, `lingonberry_self_config`

## Configuration
- Config: `~/.lingonberry/config.json`
- API Token: `~/.lingonberry/api.token` (0600)
- Keychain: `service=lingonberry-router`, slots `kc:<provider>:<label>`
- fnox: Keys resolved at dispatch time (NIM_1–5, GOOGLE_STUDIO_API, GROQ_API_KEY)

## External Resources
Ingest via ego-browser skill (local CLI, not a worker):
```bash
lingonberry-core run "Scrape X post https://x.com/plusxbt/status/2126391346361475106" --worker pi:nim
```

## Delegate Through Lingonberry Only
**Rule**: Always dispatch via `lingonberry-core run|fanout|route`. Never invoke a worker's internal subagents directly — Lingonberry enforces key isolation, gates, receipts, and escalation.

## Development
```bash
cd core
cargo test --locked
cargo build --release --locked
cd ../ui/macos-swift
swift build -c release
```