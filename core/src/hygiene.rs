use crate::channels::dedup_memory_note;
use crate::config::lingonberry_home;
use crate::harness::git_repo_root;
use crate::storage::SqliteStore;
use crate::types::{HygieneReport, RunState};
use chrono::Utc;
use std::collections::BTreeSet;
use std::fs;
use std::process::Command;
use std::time::SystemTime;

pub fn prune_stale_worktrees(store: &SqliteStore, max_age_days: u64) -> (usize, usize, Vec<String>) {
    let wt_root = lingonberry_home().join("worktrees");
    if !wt_root.exists() {
        return (0, 0, Vec::new());
    }
    let active_paths: BTreeSet<String> = store
        .list_runs()
        .into_iter()
        .filter(|r| matches!(r.state, RunState::Running | RunState::Leased))
        .filter_map(|r| r.worktree_path)
        .collect();

    let mut removed = 0usize;
    let mut skipped = 0usize;
    let mut errors = Vec::new();

    let Ok(entries) = fs::read_dir(&wt_root) else {
        return (0, 0, errors);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let path_str = path.to_string_lossy().into_owned();
        if active_paths.contains(&path_str) {
            skipped += 1;
            continue;
        }
        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(e) => {
                errors.push(e.to_string());
                continue;
            }
        };
        let mtime = meta.modified().unwrap_or_else(|_| SystemTime::now());
        let age_days = mtime
            .elapsed()
            .map(|d| d.as_secs_f64() / 86_400.0)
            .unwrap_or(0.0);
        if age_days < max_age_days as f64 {
            skipped += 1;
            continue;
        }

        let removed_via_git = git_repo_root(&path)
            .and_then(|root| {
                Command::new("git")
                    .args(["worktree", "remove", "--force", &path_str])
                    .current_dir(root)
                    .status()
                    .ok()
                    .map(|s| s.success())
            })
            .unwrap_or(false);

        if removed_via_git || fs::remove_dir_all(&path).is_ok() {
            removed += 1;
        } else {
            errors.push(format!("failed to remove {}", path.display()));
        }
    }

    (removed, skipped, errors)
}

pub fn run_hygiene(
    store: &SqliteStore,
    retention_days: u64,
    worktree_days: u64,
    dedup_memory: bool,
    vacuum: bool,
) -> HygieneReport {
    let (skipped_active_runs, deleted_runs, deleted_receipts, deleted_tickets, deleted_specs, vacuumed) =
        store
            .hygiene_retention_tx(retention_days, vacuum)
            .unwrap_or((false, 0, 0, 0, 0, false));
    let (worktrees_removed, worktrees_skipped, worktree_errors) =
        prune_stale_worktrees(store, worktree_days);

    if dedup_memory {
        let _ = dedup_memory_note(store, "hygiene", "Periodic hygiene sweep completed");
    }

    HygieneReport {
        ok: worktree_errors.is_empty(),
        ran_at: Utc::now().to_rfc3339(),
        skipped_active_runs,
        deleted_runs,
        deleted_receipts,
        deleted_tickets,
        deleted_specs,
        vacuumed,
        worktrees_removed,
        worktrees_skipped,
        worktree_errors,
        memory_hashes_tracked: store.count_memory_hashes(),
        vector_index_status: store.vector_index_status(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hygiene_runs_cleanly_on_empty_store() {
        let store = SqliteStore::open_in_memory().unwrap();
        let report = run_hygiene(&store, 30, 7, true, false);
        assert!(report.ok);
        assert!(!report.skipped_active_runs);
        assert_eq!(report.memory_hashes_tracked, 1);
    }
}
