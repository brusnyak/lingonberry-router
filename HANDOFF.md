# Lingonberry Router — Temporary Operational Handoff

> **Note**: This is a temporary operational handoff document tracking post-compaction audit fixes and verification status. Product-facing documentation lives in `README.md`, `AGENTS.md`, and `docs/`.

---

## 1. Verified Fixes Applied in This Pass

1. **P0 Credential Isolation (`core/src/config.rs`, `core/src/discovery.rs`, `core/src/server.rs`, `core/src/sandbox.rs`)**:
   - Added dedicated `ensure_proxy_token()` stored at `~/.lingonberry/proxy.token` (`0600`) with `px_` prefix.
   - Updated `configure_pi_rust` in `discovery.rs` to configure Pi with `ensure_proxy_token()` instead of the owner's privileged `api_token`.
   - Updated `server.rs` worker execution to explicitly strip `LINGONBERRY_API_TOKEN` and all raw provider keys (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`, `NVIDIA_API_KEY`, etc.) from child processes before spawn.
   - Child processes receive only `LINGONBERRY_PROXY_TOKEN` and local OpenAI loopback proxy URLs (`http://127.0.0.1:{port}/v1`).
   - Hardened `build_macos_seatbelt_profile` to explicitly deny reads on `~/.lingonberry/api.token`, `~/.lingonberry/secrets.env`, and `~/.lingonberry/secrets`.

2. **P1 Fail-Closed Gate & Worktree Execution (`core/src/server.rs`)**:
   - Fixed gate evaluation in `server.rs:3812`: a gate passes if and only if `gate_res.passed == Some(true) && gate_res.status == "passed"`. Non-run, skipped, or missing gate results fail closed.
   - Fixed worktree silent fallback: if `effective_worktree` is true and worktree creation fails, the run immediately fails closed into `RunState::Blocked` rather than running unprotected in `base_cwd`.
   - Enabled worktree isolation for graph nodes in `server.rs:3880`: `use_worktree: !node.path_globs.is_empty() || node.sandbox_tier.is_some()`.

3. **P1 Nested Glob Overlaps & Untracked Files Guard (`core/src/chopper.rs`, `src/client/lib/chopEval.ts`, `core/src/spec_engine.rs`)**:
   - Implemented `globs_overlap(a, b)` in Rust (`chopper.rs`) and TypeScript (`chopEval.ts`) to detect exact matches, wildcard containment (`**`), and nested directory prefix overlaps (e.g., `core/**` vs `core/src/**`).
   - Updated `enforce_disjoint_path_globs` and `count_path_glob_overlaps` to use `globs_overlap`.
   - Updated `check_diff_scope_guard` in `spec_engine.rs` to query both `git diff --name-only HEAD` and `git ls-files --others --exclude-standard`, ensuring newly created untracked files are inspected against allowed path globs.

4. **Linux Bubblewrap Sandbox & CI Fix (`core/src/sandbox.rs`, `src/types.ts`, `.github/workflows/ci.yml`)**:
   - Added `SandboxTier::Bubblewrap` (`bwrap`) support on Linux with root read-only bind, `/tmp` tmpfs, private PID/IPC/UTS namespaces, and masking of `~/.ssh`, `~/.aws`, `~/.gnupg`, and `~/.lingonberry/api.token`.
   - Fixed CI failure by adding `cargo generate-lockfile` before `--locked` verification in `.github/workflows/ci.yml`.

---

## 2. Web Suite Verification (Host Environment)

The following tests run and pass in the current Linux Node.js environment:
- `npx vitest run`: **14/14 passing across 4 test suites** (`chopEval.test.ts`, `MenuBarGiga.test.tsx`, `SetupLibraryPage.test.tsx`, `routerClient.test.ts`).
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

Test proxy token isolation:
```sh
PROXY_TOKEN=$(cat ~/.lingonberry/proxy.token)
# /v1/models should succeed with proxy token:
curl -s http://127.0.0.1:8799/v1/models -H "Authorization: Bearer $PROXY_TOKEN" | jq .

# Administrative /api/run endpoint should be REJECTED (401 Unauthorized) with proxy token:
curl -s -X POST http://127.0.0.1:8799/api/run -H "Authorization: Bearer $PROXY_TOKEN" -H "Content-Type: application/json" -d '{"prompt":"test"}' | jq .
```

---

## 4. Cross-Platform Scope: Windows & Linux Roadmap

### Linux:
- **Sandbox**: Bubblewrap (`bwrap`) tier implemented in `core/src/sandbox.rs` with safe flags.
- **Secrets**: Default fallback uses `~/.lingonberry/secrets.env` (`0600`). FreeDesktop Secret Service API integration planned.
- **System Monitoring**: `sysinfo` handles CPU, RAM, and disk metrics on Linux.
- **System Jobs**: `core/src/cron.rs` supports `systemctl --user list-timers` and user `crontab`.

### Windows:
- **Sandbox**: Job Objects for CPU/memory limits; Docker Desktop / Windows Containers for process isolation.
- **Secrets**: Windows DPAPI (`CryptProtectData`) or Credential Manager for user-scoped encrypted key storage.
- **Path Confinement**: Normalize Windows backslashes `\` to standard Unix-style paths in glob matching (`matches_any_glob`).
- **System Jobs**: `core/src/cron.rs` queries `schtasks /query /fo csv`.


