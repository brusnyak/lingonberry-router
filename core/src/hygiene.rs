use crate::channels::dedup_memory_note;
use crate::config::lingonberry_home;
use crate::harness::WorktreeHandle;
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
    // Worktrees of live runs, and of runs held for the owner (needs_approval / conflict /
    // apply_failed), are never pruned: they are the only copy of unapplied work.
    let active_paths: BTreeSet<String> = store
        .list_runs_limited(1_000_000)
        .into_iter()
        .filter(|r| {
            matches!(r.state, RunState::Running | RunState::Leased)
                || matches!(r.failure_class.as_deref(), Some("needs_approval" | "apply_failed"))
                || matches!(r.worktree_status.as_deref(), Some("needs_approval" | "conflict"))
        })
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

        // Resolve the owning repo from the worktree's common git dir (not the worktree itself).
        let repo_root = Command::new("git")
            .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
            .current_dir(&path)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| std::path::PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
            .and_then(|g| g.parent().map(|p| p.to_path_buf()));
        if let Some(root) = &repo_root {
            // Keep a fork-point patch before deleting anything.
            let handle = WorktreeHandle { repo_root: root.clone(), worktree_path: path.clone() };
            if handle.save_patch().is_none() {
                errors.push(format!("not pruned, patch could not be saved: {}", path.display()));
                continue;
            }
        }
        let removed_via_git = repo_root
            .as_ref()
            .map(|root| {
                let ok = Command::new("git")
                    .args(["worktree", "remove", "--force", &path_str])
                    .current_dir(root)
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
                let _ = Command::new("git").args(["worktree", "prune"]).current_dir(root).status();
                ok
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

    fn git(dir: &std::path::Path, args: &[&str]) {
        let o = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
            .args(args).current_dir(dir).output().unwrap();
        assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    }

    fn held_run(id: &str, wt: &std::path::Path, status: Option<&str>) -> crate::types::Run {
        serde_json::from_value(serde_json::json!({
            "id": id, "created_at": "2026-01-01T00:00:00Z", "worker": "w", "prompt": "p",
            "state": "blocked", "worktree_path": wt.to_string_lossy(), "worktree_status": status,
            "steps": [], "artifact_files": [], "recall_hits": [], "patch_proposal_ids": []
        })).unwrap()
    }

    #[test]
    fn prune_keeps_held_worktrees_and_saves_a_patch_before_pruning_others() {
        let _env = crate::HOME_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("lb_home");
        std::env::set_var("LINGONBERRY_HOME", &home);
        let repo = tmp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        fs::write(repo.join("f.txt"), "1\n").unwrap();
        git(&repo, &["init", "-q"]);
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-qm", "base"]);
        let held = home.join("worktrees/held");
        let stale = home.join("worktrees/stale");
        fs::create_dir_all(home.join("worktrees")).unwrap();
        for w in [&held, &stale] {
            git(&repo, &["worktree", "add", "-q", "--detach", w.to_str().unwrap(), "HEAD"]);
            fs::write(w.join("new.txt"), "work\n").unwrap();
        }
        let store = SqliteStore::open_in_memory().unwrap();
        store.insert_run(&held_run("r1", &held, Some("needs_approval"))).unwrap();
        let (removed, _skipped, errors) = prune_stale_worktrees(&store, 0);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(removed, 1);
        assert!(held.exists(), "held worktree must survive");
        assert!(!stale.exists());
        let patch = fs::read_to_string(home.join("patches/stale.patch")).unwrap();
        assert!(patch.contains("new.txt"), "{patch}");
        let list = Command::new("git").args(["worktree", "list"]).current_dir(&repo).output().unwrap();
        assert!(!String::from_utf8_lossy(&list.stdout).contains("stale"), "stale metadata left behind");
    }

    #[test]
    fn hygiene_runs_cleanly_on_empty_store() {
        let store = SqliteStore::open_in_memory().unwrap();
        let report = run_hygiene(&store, 30, 7, true, false);
        assert!(report.ok);
        assert!(!report.skipped_active_runs);
        assert_eq!(report.memory_hashes_tracked, 1);
    }
}
