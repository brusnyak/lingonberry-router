# macOS installation and upgrades

Upgrade executable components without resetting configuration, history, tokens,
or Keychain. Do not remove `~/.lingonberry` or agent MCP configuration to upgrade.

## 1. Verify the desired revision

Use a commit with passing CI. Release publication checks main CI for the exact
commit; CI tests the installer transaction and builds the app and DMG.

## 2. Install or replace from a downloaded DMG

Download the DMG for your architecture from the website or GitHub Releases,
open it, drag Lingonberry Router.app into Applications, then open the app there.
No shell setup or developer tools are part of this normal journey. Ad-hoc signing
is not notarization; macOS may require approval in Privacy & Security.

For an update, quit the app first and choose Replace in Finder. Preserve the
existing `~/.lingonberry` and Keychain entries. Back up data and the previous app:
Finder replacement does not provide automatic rollback. Restart existing agent
MCP sessions after the update. A previous independently running daemon may need
to be closed before the new app can start; do not terminate an unknown listener.

UNVERIFIED acceptance: clean-account installation from the exact downloaded DMG,
first-launch readiness without shell setup, settings/history/credential retention,
and a failed-update recovery that restores a usable prior version. Script tests
alone do not satisfy these checks.

## Optional developer transactional installer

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

## 3. Real E2E, Unbloat & Acceptance Verification Checklist (After Onboarding Keys)

Once synced on macOS with at least one free key in **Menu Bar -> Setup -> Keys** (or `ollama serve`):

1. **Menu Bar Compact & Switch-to-Dashboard State**:
   - Confirm the monochrome branching lingonberry icon adapts cleanly to Light & Dark menu bars.
   - Click any Recent/Live session row in Compact mode or click **Dashboard** / **Pop-out** to jump straight into Classic session inspection (log tail, changed files, diff, `Apply` / `Discard`), or open **Setup -> Trust** to inspect 24h per-worker Doctor health.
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
3. **Context Unbloating & Startup Token Check**:
   - Audit always-loaded docs & dormant skills and archive stale entries reversibly:
     ```sh
     lingonberry check .
     lingonberry check --apply --all-stale
     lingonberry brief "fix flaky sqlite concurrency test"
     ```
4. **Worktree Isolation, Gate Verification, Inspect & Kill**:
   - Dispatch a gated run inside an isolated `git worktree` and verify `done` requires a passing gate:
     ```sh
     lingonberry-core run "List crate modules and verify cargo test passes" --worktree --gate test
     lingonberry-core run "Summarize repo layout" --worker pi:nim # completes as unverified without --gate
     lingonberry-core inspect <run_id>
     ```
   - While a long run executes, confirm inline `Kill` (UI or `lingonberry-core kill <run_id|pid>`) terminates the child process group cleanly and marks the session `killed`.
   - Confirm clean base git state afterwards (`git status --short` and `git worktree list`).
5. **Doctor & 50-Run Local Smoke Acceptance**:
   - Confirm `lingonberry-core doctor` verifies `all_workers_can_answer` and exits non-zero if a configured worker is unreachable.
   - Run 50 consecutive mixed smoke runs across your configured local/free workers (`pi:nim`, `pi:google`, `codex`, `claude`, etc.) and verify >= 48/50 pass with classified failures on any misses.

---

## 4. Next Milestones (Only After Local Acceptance Passes)

Per project discipline, keep core routing frozen until local verification and 50 mixed smoke runs pass:

1. **Measure Before/After Session Startup Tokens**: Compare initial Claude/Codex context token count before and after unbloating `CLAUDE.md` + archiving dormant skills into `~/.lingonberry/archive/skills/`.
2. **Large Doc Section Splitting (the removed FEATURE_DESIGN.md (git history))**: If oversized rule files remain, split `CLAUDE.md` / `AGENTS.md` headings into cold-indexed skill chunks loaded on demand via `lb_skill`.
3. **Optional `--compact` Receipt Format & Web Dashboard Sync**: Once macOS + Rust core are rock-solid in daily use, optionally mirror the new Doctor/inspect views in the web UI (`src/client/`).

