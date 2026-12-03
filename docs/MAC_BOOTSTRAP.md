# macOS installation and upgrades

Upgrade executable components without resetting configuration, history, tokens,
or Keychain. Do not remove `~/.lingonberry` or agent MCP configuration to upgrade.

## 1. Verify the desired revision

Use a commit with passing CI. Release publication checks main CI for the exact
commit; CI tests the installer transaction and builds the app and DMG.

## 2. Install or replace

From source, run `./scripts/install_mac.sh`. It tests Rust and Swift, builds a
matching bundle, then installs it. From a release, verify the downloaded DMG's
SHA256 checksum, mount it, then run:

```sh
bash "/Volumes/Lingonberry Router/Lingonberry Router.app/Contents/Resources/install_app.sh"
```

The installer checks the bundle, stops only an identified Lingonberry listener,
backs up the previous app and CLI executables, replaces them, and checks daemon
health. Existing Cargo/local/Homebrew command paths become links to the bundled
core, so later updates use the same path. Restart agent MCP sessions afterwards.
Do not run the bundled installer from the already installed app; use the new
mounted/staged app as its source.

Backups: `~/Library/Application Support/Lingonberry Router/backups/upgrade-*`.
Each contains `previous.app`, numbered legacy executables, and `link-paths.txt`.
Failed replacements restore the old executables automatically. The installer also saves a consistent SQLite snapshot plus config and token
copies with restricted permissions. Automatic rollback restores executables;
restore the database snapshot separately if a schema migration needs reversal.
Keychain entries are retained in place.

Inspect the installed revision and verify readiness:

```sh
cat "/Applications/Lingonberry Router.app/Contents/Resources/build-info.json"
lingonberry-core doctor
lingonberry check . "fix flaky sqlite concurrency test"
curl -sf http://127.0.0.1:8799/health
```

These checks do not prove that a provider can execute a real task; run a bounded
live-worker smoke check separately after configuring the chosen provider.

---

## 3. Real E2E & Git Worktree Verification Checklist (After Onboarding Keys)

Once you add at least one free key in **Menu Bar -> Setup -> Keys** (or start `ollama serve`):

1. **Menu Bar Icon & Idle State**:
   - Confirm the monochrome branching lingonberry icon adapts cleanly to both Light & Dark macOS menu bars.
   - Open the popover when idle: the Routing Graph collapses to a 1-line summary and idle worker cards remain hidden.
2. **Bearer Auth Enforcement**:
   - Unauthenticated mutation must fail (`401`):
     ```sh
     curl -i -X POST http://127.0.0.1:8799/api/rescan
     ```
   - Authenticated mutation must succeed (`200`):
     ```sh
     TOKEN="$(cat ~/.lingonberry/api.token)"
     curl -sf -H "Authorization: Bearer $TOKEN" -X POST http://127.0.0.1:8799/api/rescan | jq .ok
     ```
3. **Real Worktree Isolation, Gate Verification & Cleanup**:
   - Before running, record your baseline worktrees and confirm a clean working tree:
     ```sh
     git status --short
     git worktree list
     ```
   - Dispatch a real verified run inside an isolated temporary `git worktree`:
     ```sh
     lingonberry-core run "List crate modules and verify cargo test passes" --worktree --gate test
     ```
   - While running, open the Menu Bar popover to confirm live **Caller -> Router -> Worker** curves and the `Kill` PID button render cleanly.
   - After completion, confirm your main checkout stayed untouched and no orphan worktree dirs leaked:
     ```sh
     git status --short
     git worktree list
     ls -la /tmp/lb-wt 2>/dev/null || true
     ```
4. **Read-Only Host Cron Boundary**:
   - Confirm discovered host `launchd` / `crontab` entries appear read-only (`scope = "discovered"`) and never execute as LLM dispatches.
5. **Kiro SHA-256 Spec Lock**:
   - Create a draft spec in **Setup -> Overnight** (or via `/api/specs`), confirm running an unapproved draft is rejected, then approve/sign and execute it against a scoped `allowed_path_globs` target.

---

## 4. Continuation Tasks for Your Local Mac Agent

Once synced on macOS, your local agent can complete these macOS-only native items directly against real Xcode/macOS APIs:

1. **Worktree GC + Failure Post-Mortem Capture (`git worktree prune`)**:
   - When a `--worktree` run fails a verification gate, snapshot `git diff`, failing gate stderr, model/provider metadata, and `run_id` into `~/.lingonberry/failures/<run_id>.md` (so overnight roast/critic memory never loses the failure context), **then** immediately remove the temporary worktree and run `git worktree prune`.
   - On daemon startup (`core/src/server.rs`) and after SIGTERM/timeout cleanup, prune any remaining stale worktrees and orphaned `/tmp/lb-wt/*` directories left by hard-killed runs.
2. **Launch at Login (`SMAppService`)**:
   - Add a native macOS `SMAppService.mainApp` toggle inside `ui/macos-swift/Sources/LingonberryBar/Views/SetupSheetView.swift` so `Lingonberry Router.app` can start automatically with your Mac session.
3. **Live Keychain + `pi-rust` Smoke Suite**:
   - Run an authenticated end-to-end smoke script hitting `/api/keys/test`, `/v1/chat/completions` (via `pi-rust`), `--worktree --gate test`, and `/api/kill/{pid}` against a dummy long-running worker.
4. **Optional Single-Source Design System (`design/tokens.json`)**:
   - If iterating on the marketing site and macOS UI together, extract shared palette/spacing tokens into `design/tokens.json` so Tailwind (`src/index.css`) and SwiftUI (`PopoverView.swift`) generate from one source of truth, and keep any 3D/hero artwork strictly on the web hero rather than inside the menu bar tray.

