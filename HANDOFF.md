# Lingonberry Router — Temporary Operational Handoff

> **Note**: This is a temporary operational handoff document tracking post-compaction audit fixes and verification status. Product-facing documentation lives in `README.md`, `AGENTS.md`, and `docs/`.

---

## 1. Verified Fixes Applied in This Pass

1. **Compilation Breakage Fixed (`core/src/agents.rs`)**:
   - Resolved the undefined `crate::harness::load_matching_steering` call by wiring `crate::spec_engine::load_matching_steering` with token hints and workspace `cwd`.
2. **GraphBuilder DAG Wave Timeout & Concurrent Wave Execution (`core/src/server.rs`)**:
   - Replaced the hardcoded 3.6-second (`30 × 120ms`) polling cap with `cli_timeout_s` deadline polling (default 180s, clamp 30–900s).
   - Implemented concurrent node execution in waves (`futures_util::future::join_all`), propagated `path_globs` to graph nodes, and added explicit `timed_out` handling with PID cancellation.
   - Fixed silent graph completion when an `Agent` or `NestedGraph` node failed without a downstream retry edge.
3. **OpenAI-Compatible `/v1/models` Proxy Route (`core/src/server.rs`, `core/src/discovery.rs`)**:
   - Added `GET /v1/models` on the `/v1/*` proxy layer returning OpenAI-formatted models from all configured and discovered providers (`nim`, `google`, `deepseek`, `groq`, etc.).
   - Added `provider_models` catalog helper in `discovery.rs` and unit tests in `server.rs`.
4. **Eliminated `ROUTER_MODEL` Global Env Race (`core/src/server.rs`, `core/src/mcp.rs`, `core/src/main.rs`)**:
   - Replaced process-wide `std::env::set_var("ROUTER_MODEL", ...)` with explicit `model_override: Option<String>` in `DispatchOptions` and `RunBody.model`.
   - Thread-safe and race-free during concurrent `fanout` or multi-client MCP requests.
5. **Fixed Auto-Promotion Double-Dispatch (`core/src/server.rs`)**:
   - When a complex prompt is auto-promoted to a DAG, `post_run` starts the DAG asynchronously and returns a clean coordination `Run` record linked to the graph execution (`fanout_group: exec.execution_id`).
   - Removed the conflicting secondary `read_only: true` worker dispatch that triggered Seatbelt denial errors.
6. **Orchestrator → Fast/Cheap Executor Model Probing (`core/src/capabilities.rs`)**:
   - Tagged strong orchestrators (`gemini-4-neon`, `gemini-2.5-pro`, `nemotron-3-ultra-550b`, `deepseek-reasoner`) and fast/cheap executors (`deepseek-v4-flash`, `nemotron-3.5-bolt-e4b`, `groq`).
   - Injected non-interactive execution directives into cooked prompts to prevent conversational preamble ("Hi there!...") in `pi -p` and direct API calls.
7. **Anti-Drift Self-Config Guardrails (`core/src/agents.rs`)**:
   - Upgraded generated `lingonberry-router/SKILL.md`, `CONSTITUTION.md`, and light-pointer snippets for `claude`, `codex`, and `opencode` to mandate tool/schema inspection before execution and require passing gates before claiming success.

---

## 2. Web Suite Verification (Host Environment)

The following tests run and pass in the current Linux Node.js environment:
- `npx vitest run`: **13/13 passing across 4 test suites** (`chopEval.test.ts`, `MenuBarGiga.test.tsx`, `SetupLibraryPage.test.tsx`, `routerClient.test.ts`).
- `npm run build`: Succeeded (`vite build` production bundle).
- `npx tsc --noEmit`: Clean (0 type or syntax errors).

---

## 3. Green Light: Local macOS Verification Commands

The repository is synchronized and ready for local testing on macOS:

```sh
# 1. Verify Rust Core compiles and passes unit + e2e tests
cd core
cargo test --locked
cargo build --release --locked

# 2. Verify SwiftUI Menu Bar compiles and tests pass
cd ../ui/macos-swift
swift test
swift build -c release

# 3. Test installation
cd ../scripts
./build_mac_app.sh --install

# 4. Initialize and run strict health check
lingonberry-core init --yes
lingonberry-core doctor --strict

# 5. Start loopback daemon and test proxy
lingonberry-core serve 127.0.0.1:8799
```

In a separate terminal, test the new `/v1/models` endpoint:
```sh
TOKEN=$(cat ~/.lingonberry/api.token)
curl -s http://127.0.0.1:8799/v1/models -H "Authorization: Bearer $TOKEN" | jq .
```

---

## 4. Cross-Platform Scope: Windows & Linux Roadmap

While macOS testing proceeds locally, the following architectural items are scoped for Linux and Windows parity:

### Linux:
- **Sandbox**: Add Bubblewrap (`bwrap`) isolation as an alternative to `seatbelt` for unprivileged sandboxing of CLI workers (`--ro-bind / / --bind <worktree> <worktree> --tmpfs /tmp`).
- **Secrets**: Current fallback uses `~/.lingonberry/secrets.env` (`0600`). Integrate optional `secret-service` / FreeDesktop Secret Service API via `libsecret` when available.
- **System Monitoring**: `sysinfo` already handles CPU, RAM, and disk metrics on Linux.
- **System Jobs**: `core/src/cron.rs` already supports `systemctl --user list-timers` and user `crontab`.
- **UI**: Tauri v2 (`tray/`) packaging with `libayatana-appindicator3-dev` / SNI tray.

### Windows:
- **Sandbox**: Job Objects for CPU/memory confinement; Docker Desktop / Windows Containers for process isolation.
- **Secrets**: Windows DPAPI (`CryptProtectData`) or Credential Manager for user-scoped encrypted key storage.
- **Path Confinement**: Normalize Windows backslashes `\` to standard Unix-style paths in glob matching (`matches_any_glob`).
- **System Jobs**: `core/src/cron.rs` already queries `schtasks /query /fo csv`.
- **UI**: Tauri v2 (`tray/`) with Windows notification area (`NotifyIcon`).

