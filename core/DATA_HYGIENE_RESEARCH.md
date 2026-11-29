# Lingonberry Router — Data Hygiene Cron Design (Research)

**Status:** Research / design spec (not yet implemented)  
**Scope:** `~/.lingonberry/` home directory: SQLite WAL DB, git worktrees, markdown memory files, vector index (planned)  
**Scheduler:** macOS `launchd` LaunchAgent (loopback-only, owner-controlled)

---

## 1. Layout & assumptions

| Concern | Location (default) | Notes |
|---|---|---|
| SQLite DB | `~/.lingonberry/router.db` | WAL mode, `created_at` stored as ISO-8601 TEXT |
| Worktrees | `~/.lingonberry/worktrees/wt-<run_id>/` | Created by `harness::WorktreeHandle::create` |
| Markdown memory | `~/.lingonberry/memory/MEMORY.md` | Appended by `channels::append_shared_memory_note` |
| Steering rules | `~/.lingonberry/steering/*.md` | Project-scoped markdown rules |
| Vector index | (planned, not in codebase) | No embedding/store dependency yet |
| Config | `~/.lingonberry/config.json` | `lingonberry_home()` in `config.rs` |

Existing relevant code:
- `src/storage.rs` — `SqliteStore`, tables `runs`, `receipts`, `overnight_tickets`, `kiro_specs`
- `src/harness.rs` — `WorktreeHandle::{create, cleanup}`, worktree dir under `lingonberry_home().join("worktrees")`
- `src/channels.rs` — `ensure_gateway_memory`, `append_shared_memory_note`
- `src/cron.rs` — read-only OS cron/launchd scanner + `tick_jobs` for Lingonberry-managed jobs
- `sha2 = "0.10"` is already a dependency (SHA-256 available)

---

## 2. Component A — 30-day run retention (SQL)

### Retention policy
| Table | Retention | Rationale |
|---|---|---|
| `runs` | 30 days | Full run records incl. prompts/output — purge after 30d |
| `receipts` | 30 days | Cryptographic routing audit trail — purge after 30d |
| `overnight_tickets` | 30 days | Unattended run tickets — purge after 30d |
| `kiro_specs` | 90 days | Spec manifests — longer retention, separate sweep |

### SQL (run inside `SqliteStore` via a new `hygiene_retention` method)

```sql
-- Runs older than 30 days
DELETE FROM runs
WHERE datetime(created_at) < datetime('now', '-30 days');

-- Receipts older than 30 days
DELETE FROM receipts
WHERE datetime(created_at) < datetime('now', '-30 days');

-- Overnight tickets older than 30 days
DELETE FROM overnight_tickets
WHERE datetime(created_at) < datetime('now', '-30 days');

-- Kiro specs older than 90 days (separate cadence, same job)
DELETE FROM kiro_specs
WHERE datetime(created_at) < datetime('now', '-90 days');

-- Vacuum to reclaim pages (SQLite WAL; cheap when infrequent)
VACUUM;
```

### Implementation notes
- `created_at` is stored as ISO-8601 TEXT (`2026-11-29T07:42:00Z`), so `datetime()` comparison works directly.
- Run this inside a single transaction for atomicity.
- Return a `HygieneReport` with `deleted_runs`, `deleted_receipts`, `deleted_tickets`, `deleted_specs`, `vacuumed: bool`.
- Guard: only run when the DB is not under heavy write load (skip if a run is `Running`/`Leased` — check `SELECT COUNT(*) FROM runs WHERE state IN ('running','leased')`).
- WAL checkpoint before vacuum: `PRAGMA wal_checkpoint(TRUNCATE);`

---

## 3. Component B — 7-day worktree prune

### Policy
- Worktrees older than 7 days (mtime of the worktree directory) are candidates for removal.
- Before removing a worktree dir, verify the git worktree is registered: `git worktree list --porcelain` in the repo root. If the path still appears, run `git worktree remove --force <path>` first, then `rm -rf` the directory as a fallback.
- Also run `git worktree prune` in each known repo root to clean up stale administrative files (worktrees whose dirs were already deleted manually).
- Skip worktrees tied to runs still in `Running`/`Leased` state (cross-reference `runs.worktree_path`).

### Implementation sketch (Rust, new method `prune_worktrees` in `storage.rs` or `harness.rs`)

```rust
pub fn prune_worktrees(&self, max_age_days: u64) -> WorktreePruneReport {
    let cut_off = now_sec() - (max_age_days as f64 * 86_400.0);
    let wt_root = lingonberry_home().join("worktrees");
    let mut removed = 0usize;
    let mut skipped = 0usize;
    let mut errors = Vec::new();

    // 1. Collect worktree paths still in use by active runs
    let active_paths: Vec<String> = self.list_runs()
        .into_iter()
        .filter(|r| matches!(r.state, RunState::Running | RunState::Leased))
        .filter_map(|r| r.worktree_path)
        .collect();

    // 2. Scan worktree directories
    if let Ok(entries) = fs::read_dir(&wt_root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() { continue; }

            // Skip if referenced by an active run
            if active_paths.iter().any(|p| path.to_string_lossy() == *p) {
                skipped += 1;
                continue;
            }

            // Age check via directory mtime
            let meta = match entry.metadata() { Ok(m) => m, Err(e) => { errors.push(e.to_string()); continue; } };
            let mtime = meta.modified().unwrap_or(SystemTime::now());
            let age_days = mtime.elapsed().map(|d| d.as_secs_f64() / 86_400.0).unwrap_or(0.0);

            if age_days < max_age_days as f64 {
                continue;
            }

            // Find the git repo root for this worktree, then remove via git
            let repo_root = git_repo_root(&path);
            let removed_ok = match repo_root {
                Some(root) => Command::new("git")
                    .args(["worktree", "remove", "--force", path.to_str()?])
                    .current_dir(&root)
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false),
                None => false,
            };

            if !removed_ok {
                // Fallback: blunt directory removal + git worktree prune later
                let _ = fs::remove_dir_all(&path);
                removed_ok = !path.exists();
            }

            if removed_ok { removed += 1; }
            else { errors.push(format!("failed to remove {}", path.display())); }
        }
    }

    // 3. Prune stale git worktree admin files in known repo roots
    // (callers pass repo roots; or scan parent of wt_root's git repos)
    WorktreePruneReport { removed, skipped, errors }
}
```

### Safety guards
- Never prune a worktree path referenced by a `Running`/`Leased` run.
- Never prune outside `~/.lingonberry/worktrees/`.
- Log each removal to `~/.lingonberry/logs/hygiene.log`.

---

## 4. Component C — Vector index freshness check

### Context
No vector index / embedding dependency exists in the codebase yet (`Cargo.toml` has no `embedding`, `chromadb`, `faiss`, etc.). This component is a **freshness-monitoring stub** that can be wired to a real vector store later.

### Design
Add a lightweight tracking table so the hygiene job can report whether the vector index is stale:

```sql
CREATE TABLE IF NOT EXISTS vector_index_meta (
    id TEXT PRIMARY KEY DEFAULT 'main',
    last_refreshed_at TEXT NOT NULL,
    vector_count INTEGER NOT NULL DEFAULT 0,
    provider TEXT,           -- e.g. "local-embeddings", "ollama", "none"
    status TEXT NOT NULL,    -- fresh | stale | missing | unknown
    payload_json TEXT
);
```

### Freshness rule
| Condition | Status |
|---|---|
| Row missing | `missing` |
| `last_refreshed_at` older than 24h | `stale` |
| Otherwise | `fresh` |

### Implementation
- New store method `check_vector_index_freshness() -> VectorIndexStatus` that reads `vector_index_meta` and compares `last_refreshed_at` to `now - 24h`.
- The hygiene cron job records the status in its report; if `stale` or `missing`, it logs a reminder but does **not** auto-rebuild (rebuild requires an embedding provider not yet configured).
- Future hook: when a vector indexing job runs, it upserts `vector_index_meta` with `last_refreshed_at = now()` and `vector_count = <N>`.

---

## 5. Component D — Markdown deduplication by content hash

### Context
`channels::append_shared_memory_note` appends to `~/.lingonberry/memory/MEMORY.md` unconditionally. Over time this produces duplicate notes (same session/note text appended repeatedly).

### Design
Compute a SHA-256 content hash of the note (after secret redaction, before appending). Maintain a sidecar `~/.lingonberry/memory/.seen_hashes.jsonl` (or a SQLite table `memory_hashes`) recording the last N hashes. Skip the append if the hash was seen within the dedup window (e.g., 24h).

#### Hash input
```
sha256(redacted_note_text)
```
- Use `redact_secrets` from `discovery.rs` (already applied in `append_shared_memory_note`).
- Hash only the note body, not the session-key prefix line, so identical notes across sessions are deduped.

#### Storage options
1. **SQLite table** (recommended — consistent with existing store pattern):
   ```sql
   CREATE TABLE IF NOT EXISTS memory_hashes (
       hash TEXT PRIMARY KEY,
       first_seen_at TEXT NOT NULL,
       last_seen_at TEXT NOT NULL,
       file_path TEXT NOT NULL,   -- e.g. "memory/MEMORY.md"
       count INTEGER NOT NULL DEFAULT 1
   );
   ```
2. **JSONL sidecar** — simpler, no DB migration. Append `{"hash": "...", "ts": ..., "file": "..."}` lines; keep last 10,000.

#### Deduplication rule
- If `hash` exists in `memory_hashes` with `last_seen_at > now - 24h` → skip append.
- Otherwise → insert/update row and append to MEMORY.md.

#### Rust sketch

```rust
use sha2::{Sha256, Digest};

pub fn content_hash(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    format!("{:x}", hasher.finalize())
}

pub fn append_memory_note_deduped(session_key: &str, note: &str, window_hours: u64) -> bool {
    let file = ensure_gateway_memory();
    let hash = content_hash(note);
    let now = now_sec();
    let cut_off = now - (window_hours as f64 * 3600.0);

    // Check store (or sidecar) for recent hash
    if let Some(last_seen) = memory_hash_last_seen(&hash, "memory/MEMORY.md") {
        if last_seen > cut_off {
            return false; // duplicate within window, skipped
        }
    }

    // Record hash
    upsert_memory_hash(&hash, now, "memory/MEMORY.md");

    // Append
    let sanitized = redact_secrets(note.trim());
    if sanitized.is_empty() { return false; }
    if let Ok(mut existing) = fs::read_to_string(&file) {
        existing.push_str(&format!("\n- [{session_key}] {sanitized}"));
        let _ = fs::write(&file, existing);
    }
    true
}
```

---

## 6. Component E — Launchd plist template

### File
`~/Library/LaunchAgents/com.lingonberry.router.hygiene.plist`

### Template

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>com.lingonberry.router.hygiene</string>

    <key>ProgramArguments</key>
    <array>
        <string>/Users/yegor/Developer/lingonberry-router/core/target/release/lingonberry-core</string>
        <string>hygiene</string>
        <string>--report</string>
        <string>json</string>
    </array>

    <key>StartInterval</key>
    <integer>3600</integer>
    <!-- Run every hour; retention + prune + dedup are idempotent and fast -->

    <key>RunAtLoad</key>
    <false/>
    <key>KeepAlive</key>
    <false/>
    <key>AbandonProcessGroup</key>
    <true/>

    <key>StandardOutPath</key>
    <string>/Users/yegor/.lingonberry/logs/hygiene.out.log</string>
    <key>StandardErrorPath</key>
    <string>/Users/yegor/.lingonberry/logs/hygiene.err.log</string>

    <key>WorkingDirectory</key>
    <string>/Users/yegor/.lingonberry</string>

    <key>EnvironmentVariables</key>
    <dict>
        <key>LINGONBERRY_HOME</key>
        <string>/Users/yegor/.lingonberry</string>
        <key>PATH</key>
        <string>/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin</string>
    </dict>

    <key>LowPriorityIO</key>
    <true/>
    <key>Nice</key>
    <integer>1</integer>
</dict>
</plist>
```

### Installation & lifecycle

```bash
# Install
cp com.lingonberry.router.hygiene.plist ~/Library/LaunchAgents/
launchctl load ~/Library/LaunchAgents/com.lingonberry.router.hygiene.plist

# Run on demand
launchctl start com.lingonberry.router.hygiene

# Unload
launchctl unload ~/Library/LaunchAgents/com.lingonberry.router.hygiene.plist

# Inspect
launchctl list | grep lingonberry
```

### Notes
- `StartInterval` of 3600s (hourly) is appropriate: 30-day retention and 7-day prune don't need sub-minute granularity; dedup is per-append.
- `RunAtLoad = false` avoids a run at install time (operator-triggered first run via `launchctl start`).
- `AbandonProcessGroup = true` lets the binary finish after launchd considers the job "done."
- Logs go to `~/.lingonberry/logs/` (already created by `config::save_config`).
- The `hygiene` subcommand does not exist yet in `main.rs` — it must be added (see §7).

---

## 7. New CLI command — `lingonberry-core hygiene`

Add to `main.rs` `Commands` enum:

```rust
/// Run data hygiene: retention, worktree prune, vector freshness, markdown dedup
Hygiene {
    #[arg(long)]
    report: Option<String>,   // "json" | "human" (default human)
    #[arg(long, default_value = "30")]
    retention_days: u64,
    #[arg(long, default_value = "7")]
    worktree_days: u64,
    #[arg(long)]
    no_dedup: bool,
    #[arg(long)]
    no_vacuum: bool,
}
```

### Report shape (JSON)

```json
{
  "ok": true,
  "ran_at": "2026-11-29T08:00:00Z",
  "retention": {
    "deleted_runs": 124,
    "deleted_receipts": 124,
    "deleted_tickets": 3,
    "deleted_specs": 0,
    "vacuumed": true
  },
  "worktrees": {
    "removed": 2,
    "skipped_active": 1,
    "errors": []
  },
  "vector_index": {
    "status": "stale",
    "last_refreshed_at": "2026-11-28T08:00:00Z",
    "vector_count": 0
  },
  "markdown_dedup": {
    "appended": 1,
    "skipped_duplicate": 5,
    "hashes_tracked": 89
  }
}
```

---

## 8. Open questions / out of scope

1. **Vector index backend** — No embedding dependency exists. The freshness check is a metadata tracker; a real index rebuild job is future work.
2. **Multi-user / non-macOS** — Launchd plist is macOS-specific. Linux/systemd timer and Windows scheduled-task equivalents are not covered here.
3. **Concurrent hygiene vs. active runs** — Retention skips DB when runs are `Running`/`Leased`; worktree prune skips paths in active runs. No hard lock is used; races are acceptable for a nightly/hourly best-effort job.
4. **`created_at` clock skew** — All timestamps come from the local host clock; no NTP validation.

---

## 9. Suggested file layout for implementation

```
core/
├── src/hygiene.rs          # NEW: orchestration + report structs
├── src/storage.rs          # + retention SQL, memory_hashes table, vector_index_meta table
├── src/harness.rs          # + prune_worktrees helper (or keep in hygiene.rs)
├── src/channels.rs         # + append_memory_note_deduped helper
├── src/main.rs             # + Commands::Hygiene
├── DATA_HYGIENE_RESEARCH.md # this document
├── resources/
│   └── com.lingonberry.router.hygiene.plist  # NEW: launchd template
```
