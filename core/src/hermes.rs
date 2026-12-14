//! Hermes-inspired self-healing learning loop:
//! 1. FTS5 session recall from prior completed/failed/stalled runs.
//! 2. Outcome-weighted routing priors updated on every run completion or stall.
//! 3. Anti-stall + loop-breaker detector checking age > `stall_timeout_s`, dead OS PIDs, and repeated errors.
//! 4. Trace-to-steering/skill patch proposals stored in SQLite with safe path-confined apply.

use crate::config::{lingonberry_home, Config};
use crate::cron::is_os_pid_alive;
use crate::discovery::redact_secrets;
use crate::registry::Registry;
use crate::storage::SqliteStore;
use crate::types::{
    CognitiveMode, HermesLearningSummary, Run, RunState, SessionStep, SkillPatchProposal,
};
use anyhow::{bail, Result};
use chrono::{DateTime, Utc};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use uuid::Uuid;

fn now_sec() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

pub fn normalize_error_signature(err: Option<&str>) -> String {
    let raw = err.unwrap_or("").trim();
    if raw.is_empty() {
        return String::new();
    }
    let cleaned = redact_secrets(raw).to_ascii_lowercase();
    let short: String = cleaned
        .split_whitespace()
        .take(8)
        .collect::<Vec<_>>()
        .join("_");
    if short.chars().count() > 80 {
        short.chars().take(80).collect()
    } else {
        short
    }
}

/// Filters out common chit-chat / boilerplate phrases from worker output summaries.
/// Returns None if the text is entirely chit-chat (should be replaced with a generic summary).
fn filter_chit_chat(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    // Common chit-chat patterns to filter out
    const CHIT_CHAT_PATTERNS: &[&str] = &[
        "i'm ready to help",
        "i am ready to help",
        "ready to help",
        "there's no specific task",
        "there is no specific task",
        "no specific task yet",
        "how can i help",
        "what can i do for you",
        "awaiting your",
        "waiting for your",
        "please provide",
        "let me know what you",
        "i'm here to help",
        "i am here to help",
        "happy to help",
        "at your service",
    ];
    for pattern in CHIT_CHAT_PATTERNS {
        if lower.contains(pattern) {
            return None;
        }
    }
    Some(trimmed.to_string())
}

/// Queries SQLite FTS5 `runs_fts` for compact historical recall hints relevant to the incoming prompt.
pub fn recall_similar_runs(store: &SqliteStore, prompt: &str, limit: usize) -> Vec<String> {
    store
        .search_runs_fts(prompt, limit)
        .into_iter()
        .filter_map(|(run_id, mode, worker, err_sig, summary)| {
            // Filter out chit-chat from stored summaries
            let clean = filter_chit_chat(&summary)?;
            let trimmed_summary = if clean.chars().count() > 140 {
                let prefix: String = clean.chars().take(140).collect();
                format!("{prefix}…")
            } else {
                clean
            };
            if err_sig.is_empty() {
                Some(format!("[recall {run_id} | {mode} | {worker}] {trimmed_summary}"))
            } else {
                Some(format!("[recall {run_id} | {mode} | {worker} | prev_err={err_sig}] {trimmed_summary}"))
            }
        })
        .collect()
}

/// Records run outcome into both `runs_fts` and `routing_priors`, and creates a `SkillPatchProposal`
/// if an error signature repeats `>= 2` times across recent history.
pub fn record_run_learning(store: &SqliteStore, cfg: &Config, run: &Run) -> Vec<String> {
    let mut created_proposals = Vec::new();
    let mode_str = run
        .cognitive_mode
        .unwrap_or(CognitiveMode::Execute)
        .as_str();
    let task_class = run.task_class.as_deref().unwrap_or("general_synthesis");
    let succeeded = matches!(run.state, RunState::Done) && run.gate_passed != Some(false);
    let stalled = run.stall_count > 0;
    let err_sig = normalize_error_signature(run.error.as_deref());
    let raw_summary = if succeeded {
        run.output
            .as_deref()
            .unwrap_or("completed cleanly")
            .lines()
            .next()
            .unwrap_or("completed")
            .to_string()
    } else {
        run.error
            .as_deref()
            .or(run.output.as_deref())
            .unwrap_or("failed without detail")
            .lines()
            .next()
            .unwrap_or("failed")
            .to_string()
    };
    // Filter chit-chat from summary before storing
    let summary = filter_chit_chat(&raw_summary).unwrap_or_else(|| "completed cleanly".to_string());

    let _ = store.index_run_fts(
        &run.id,
        &redact_secrets(&run.prompt),
        mode_str,
        task_class,
        &run.worker,
        &err_sig,
        &redact_secrets(&summary),
    );
    let _ = store.record_routing_outcome(
        mode_str,
        task_class,
        &run.worker,
        run.model.as_deref(),
        succeeded,
        stalled,
        run.elapsed_ms.unwrap_or(1500),
    );

    if cfg.hermes_auto_propose && (!succeeded || stalled) && !err_sig.is_empty() {
        let same_sig_hits = store
            .list_runs_limited(30)
            .into_iter()
            .filter(|r| normalize_error_signature(r.error.as_deref()) == err_sig)
            .count();
        let already_proposed = store
            .list_patch_proposals()
            .into_iter()
            .any(|p| p.trigger_signature == err_sig && p.status == "pending");

        if same_sig_hits >= 2 && !already_proposed {
            let prop_id = format!("prop-{}", &Uuid::new_v4().to_string()[..8]);
            let target_rel = format!("steering/{prop_id}.md");
            let diff = format!(
                "--- /dev/null\n+++ ~/.lingonberry/{target_rel}\n@@ -0,0 +1,6 @@\n+# Hermes Learned Guardrail ({task_class})\n+\n+- Trigger signature: `{err_sig}` ({same_sig_hits}x observed)\n+- Preferred pivot: enter `gather` diagnostics & verify build/test gate before retrying\n+- Target worker context: `{}` ({mode_str})\n",
                run.worker
            );
            let proposal = SkillPatchProposal {
                id: prop_id.clone(),
                created_at: Utc::now().to_rfc3339(),
                status: "pending".into(),
                target_path: target_rel,
                title: format!("Guardrail for recurring `{}` in {task_class}", err_sig.replace('_', " ")),
                rationale: format!(
                    "Observed {same_sig_hits} recent failures matching `{err_sig}`; injects targeted pre-flight steering."
                ),
                diff_text: diff,
                trigger_signature: err_sig,
            };
            if store.insert_patch_proposal(&proposal).is_ok() {
                created_proposals.push(prop_id.clone());
                if cfg.hermes_auto_apply_passed {
                    let _ = apply_patch_proposal(store, cfg, &prop_id, true);
                }
            }
        }
    }

    created_proposals
}

fn one_shot_watchdog_timeout(cfg: &Config) -> u64 {
    cfg.stall_timeout_s
        .clamp(30, 3600)
        .max(cfg.cli_timeout_s.clamp(5, 3600) + 60)
}

/// Checks active runs for elapsed stalls (> `stall_timeout_s`), dead OS PIDs, or repeated identical failure loops.
/// Marks stalled runs as failed with `stall_count += 1`, updates priors/FTS5, and releases stale leases.
pub fn detect_stalls_and_loops(
    store: &SqliteStore,
    registry: &Registry,
    cfg: &Config,
) -> usize {
    let active = store.list_active_runs();
    if active.is_empty() {
        return 0;
    }
    let now = Utc::now();
    // Workers return their output in one shot. Silence is not a stalled stream.
    // Allow the bounded execution deadline and completion grace before watchdog recovery.
    let timeout_s = one_shot_watchdog_timeout(cfg) as i64;
    let mut stalled_count = 0usize;

    // Detect repeated error loops on identical target prompts in recent history.
    let recent = store.list_runs_limited(20);
    let mut err_counts: BTreeMap<String, usize> = BTreeMap::new();
    for r in &recent {
        if matches!(r.state, RunState::Failed) {
            let sig = normalize_error_signature(r.error.as_deref());
            if !sig.is_empty() {
                *err_counts.entry(sig).or_insert(0) += 1;
            }
        }
    }
    let hot_loop_sig = err_counts
        .into_iter()
        .find(|(_, c)| *c >= 2)
        .map(|(s, _)| s);

    for run in active {
        let activity_ref = run
            .last_activity_at
            .as_deref()
            .unwrap_or(&run.created_at);
        let idle_s = DateTime::parse_from_rfc3339(activity_ref)
            .map(|dt| (now - dt.with_timezone(&Utc)).num_seconds())
            .unwrap_or(0);
        let age_s = DateTime::parse_from_rfc3339(&run.created_at)
            .map(|dt| (now - dt.with_timezone(&Utc)).num_seconds())
            .unwrap_or(idle_s);
        // A live dispatch owns its activity watchdog, process kill and patch snapshot.
        // Recovery must not publish a terminal failure while that task is preserving work.
        if run.log_path.is_some() && run.execution_timeout_s
            .is_some_and(|s| age_s <= s.clamp(5, 3600) as i64 + 60) {
            continue;
        }
        let dead_pid = run.os_pid.map(|pid| pid > 0 && !is_os_pid_alive(pid)).unwrap_or(false);
        let hard_expired = run.execution_timeout_s
            .map(|s| age_s >= s.clamp(5, 3600) as i64).unwrap_or(false);
        let timed_out = idle_s > timeout_s.max(run.execution_timeout_s.unwrap_or(0).clamp(0, 3600) as i64 + 60);

        if hard_expired || dead_pid || timed_out {
            let failure_cls = if hard_expired { "execution_timeout" } else if dead_pid { "stall_dead_pid" } else { "stall_timeout" };
            let reason = if hard_expired {
                format!("execution_timeout: hard deadline exceeded {}s", run.execution_timeout_s.unwrap())
            } else if dead_pid {
                format!(
                    "stall_dead_pid: worker OS pid {:?} exited without completion callback",
                    run.os_pid
                )
            } else {
                format!(
                    "stall_timeout: exceeded {}s without activity/completion (pivoting to gather diagnostics)",
                    timeout_s
                )
            };
            if !hard_expired { store.increment_run_stall_count(&run.id); }
            store.set_run_failure_class(&run.id, Some(failure_cls.into()));
            store.append_step(
                &run.id,
                SessionStep {
                    ts: now_sec(),
                    stage: if hard_expired { "execution_deadline" } else { "stall_breaker" }.into(),
                    title: if hard_expired { "Hard execution deadline expired" } else { "Anti-stall watchdog intervened" }.into(),
                    detail: reason.clone(),
                    tone: "warn".into(),
                },
            );
            store.finish_run(
                &run.id,
                RunState::Failed,
                Some((age_s.max(1) as u64) * 1000),
                Some(false),
                Some(reason),
                hot_loop_sig
                    .as_ref()
                    .map(|s| format!("Loop-breaker hint: recurring error `{s}` detected")),
                run.tokens_in,
                run.tokens_out,
            );
            if let Some(key) = run.key_name.as_deref() {
                registry.release_key(key, false, None);
            }
            if let Some(updated) = store.get_run(&run.id) {
                record_run_learning(store, cfg, &updated);
            }
            stalled_count += 1;
        }
    }

    stalled_count
}

/// Generates an on-demand proposal from recent failed/stalled runs if none is pending.
pub fn propose_from_recent_failures(store: &SqliteStore) -> Option<SkillPatchProposal> {
    let failed: Vec<Run> = store
        .list_runs_limited(30)
        .into_iter()
        .filter(|r| matches!(r.state, RunState::Failed) || r.stall_count > 0)
        .collect();
    let sample = failed.first()?;
    let sig = normalize_error_signature(sample.error.as_deref());
    let trigger = if sig.is_empty() {
        format!("manual_{}", sample.task_class.as_deref().unwrap_or("general"))
    } else {
        sig
    };
    let prop_id = format!("prop-{}", &Uuid::new_v4().to_string()[..8]);
    let target_rel = format!("steering/{prop_id}.md");
    let task_class = sample.task_class.as_deref().unwrap_or("general_synthesis");
    let diff = format!(
        "--- /dev/null\n+++ ~/.lingonberry/{target_rel}\n@@ -0,0 +1,5 @@\n+# Hermes Steering Note ({task_class})\n+\n+- Observed issue: `{trigger}`\n+- Rule: Check git dirty scope and FTS5 recall hits before dispatching edits.\n"
    );
    let proposal = SkillPatchProposal {
        id: prop_id,
        created_at: Utc::now().to_rfc3339(),
        status: "pending".into(),
        target_path: target_rel,
        title: format!("Pre-flight rule for `{}`", trigger.replace('_', " ")),
        rationale: "Generated from recent failed/stalled run trace".into(),
        diff_text: diff,
        trigger_signature: trigger,
    };
    store.insert_patch_proposal(&proposal).ok()?;
    Some(proposal)
}

/// Safely applies or rejects a `SkillPatchProposal`, writing strictly inside `~/.lingonberry/steering/`.
pub fn apply_patch_proposal(
    store: &SqliteStore,
    _cfg: &Config,
    proposal_id: &str,
    approve: bool,
) -> Result<SkillPatchProposal> {
    let Some(existing) = store.get_patch_proposal(proposal_id) else {
        bail!("proposal '{proposal_id}' not found");
    };
    if !approve {
        return store
            .update_patch_proposal_status(proposal_id, "rejected")
            .ok_or_else(|| anyhow::anyhow!("failed to update proposal status"));
    }

    let safe_root = lingonberry_home().join("steering");
    fs::create_dir_all(&safe_root)?;
    let filename = PathBuf::from(&existing.target_path)
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_else(|| format!("{proposal_id}.md"));
    let dest = safe_root.join(filename);
    let body = existing
        .diff_text
        .lines()
        .filter_map(|l| {
            if l.starts_with("+++") || l.starts_with("---") || l.starts_with("@@") {
                None
            } else if let Some(rest) = l.strip_prefix('+') {
                Some(rest)
            } else {
                Some(l)
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&dest, format!("{}\n", redact_secrets(&body)))?;

    store
        .update_patch_proposal_status(proposal_id, "applied")
        .ok_or_else(|| anyhow::anyhow!("failed to update proposal status"))
}

pub fn build_hermes_summary(store: &SqliteStore, cfg: &Config) -> HermesLearningSummary {
    let proposals = store.list_patch_proposals();
    let pending = proposals.iter().filter(|p| p.status == "pending").count();
    let applied = proposals.iter().filter(|p| p.status == "applied").count();
    let stalled_runs_detected = store
        .list_runs_limited(60)
        .into_iter()
        .filter(|r| r.stall_count > 0)
        .count();
    HermesLearningSummary {
        enabled: cfg.hermes_auto_propose,
        auto_apply_passed: cfg.hermes_auto_apply_passed,
        fts_indexed_runs: store.count_runs_fts(),
        priors_count: store.list_routing_priors().len(),
        pending_proposals: pending,
        applied_proposals: applied,
        stalled_runs_detected,
        priors: store.list_routing_priors(),
        proposals,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::RunState;

    #[test]
    fn one_shot_deadline_survives_silence_and_is_configurable_bounded() {
        let mut cfg = Config::default();
        assert_eq!(one_shot_watchdog_timeout(&cfg), 360);
        cfg.cli_timeout_s = 600;
        assert_eq!(one_shot_watchdog_timeout(&cfg), 660);
        cfg.cli_timeout_s = u64::MAX;
        cfg.stall_timeout_s = u64::MAX;
        assert_eq!(one_shot_watchdog_timeout(&cfg), 3660);
        cfg.cli_timeout_s = 0;
        cfg.stall_timeout_s = 0;
        assert_eq!(one_shot_watchdog_timeout(&cfg), 65);
    }

    #[test]
    fn watchdog_does_not_fail_silent_one_shot_at_120_seconds() {
        let store = SqliteStore::open_in_memory().unwrap();
        let mut cfg = Config::default();
        cfg.hermes_auto_propose = false;
        let discovery = crate::types::DiscoveryData {
            agents: vec![], keys: BTreeMap::new(), providers: BTreeMap::new(),
            library_dirs: vec![], ssh_hosts: vec![], git_projects: vec![], browsers: vec![],
            stores: vec![], keychain_slots: vec![],
        };
        let registry = Registry::new(&discovery, &cfg);
        let mut r = Run {
            id: "silent-run".into(),
            created_at: (Utc::now() - chrono::Duration::seconds(121)).to_rfc3339(),
            worker: "pi:nim".into(),
            caller: Some("claude".into()),
            key_name: None,
            model: Some("nemotron".into()),
            provider: Some("nim".into()),
            prompt: "Run cargo test in storage".into(),
            gate: Some("test".into()),
            state: RunState::Running,
            pid: Some(1),
            os_pid: Some(std::process::id()),
            elapsed_ms: None,
            gate_passed: None,
            gate_status: Some("not_run".into()),
            worktree_path: None,
            cost_tier: Some("free_tier".into()),
            budget_approved: Some(false),
            error: None,
            output: None,
            task_class: Some("debug_fix".into()),
            receipt_id: None,
            parent_run_id: None,
            cooked: None,
            steps: vec![],
            fanout_group: None,
            failover_from: None,
            escalation_from: None,
            sandbox_tier: None,
            host: None,
            target: None,
            artifact_files: vec![],
            complexity_tier: Some("moderate".into()),
            spec_id: None,
            tokens_in: None,
            tokens_out: None,
            cognitive_mode: Some(CognitiveMode::Execute),
            recall_hits: vec![],
            patch_proposal_ids: vec![],
            stall_count: 0,
            failure_class: None,
            log_path: None,
            pgid: None,
            last_activity_at: None,
            execution_timeout_s: None,
            worktree_status: None,
        };
        store.insert_run(&r).unwrap();
        assert_eq!(detect_stalls_and_loops(&store, &registry, &cfg), 0);
        assert_eq!(store.get_run(&r.id).unwrap().state, RunState::Running);
        // A live watchdog owns cap termination and gets time to preserve its patch.
        r.execution_timeout_s = Some(120);
        r.log_path = Some("watchdog-managed.log".into());
        store.insert_run(&r).unwrap();
        assert_eq!(detect_stalls_and_loops(&store, &registry, &cfg), 0);
        assert_eq!(store.get_run(&r.id).unwrap().state, RunState::Running);
        r.execution_timeout_s = None;
        r.log_path = None;
        // Active streaming heartbeat keeps an old run alive cleanly.
        r.created_at = (Utc::now() - chrono::Duration::seconds(500)).to_rfc3339();
        r.last_activity_at = Some(Utc::now().to_rfc3339());
        store.insert_run(&r).unwrap();
        assert_eq!(detect_stalls_and_loops(&store, &registry, &cfg), 0);
        // Without recent activity past timeout, watchdog intervenes and tags stall_timeout.
        r.last_activity_at = Some((Utc::now() - chrono::Duration::seconds(361)).to_rfc3339());
        store.insert_run(&r).unwrap();
        assert_eq!(detect_stalls_and_loops(&store, &registry, &cfg), 1);
        let failed = store.get_run(&r.id).unwrap();
        assert_eq!(failed.state, RunState::Failed);
        assert_eq!(failed.failure_class.as_deref(), Some("stall_timeout"));
    }

    #[test]
    fn repeated_failures_generate_and_safely_apply_steering_patch() {
        let _env = crate::HOME_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        std::env::set_var("LINGONBERRY_HOME", tmp.path());
        let store = SqliteStore::open_in_memory().unwrap();
        let cfg = Config::default();

        for idx in 1..=2 {
            let r = Run {
                id: format!("r-{idx}"),
                created_at: Utc::now().to_rfc3339(),
                worker: "pi:nim".into(),
                caller: Some("claude".into()),
                key_name: Some("NIM_1".into()),
                model: Some("nemotron".into()),
                provider: Some("nim".into()),
                prompt: "Run cargo test in storage".into(),
                gate: Some("test".into()),
                state: RunState::Failed,
                pid: Some(1),
                os_pid: None,
                elapsed_ms: Some(1200),
                gate_passed: Some(false),
                gate_status: Some("failed".into()),
                worktree_path: None,
                cost_tier: Some("free_tier".into()),
                budget_approved: Some(false),
                error: Some("cargo test failed: wal lock timeout".into()),
                output: None,
                task_class: Some("debug_fix".into()),
                receipt_id: None,
                parent_run_id: None,
                cooked: None,
                steps: vec![],
                fanout_group: None,
                failover_from: None,
                escalation_from: None,
                sandbox_tier: None,
                host: None,
                target: None,
                artifact_files: vec![],
                complexity_tier: Some("moderate".into()),
                spec_id: None,
                tokens_in: None,
                tokens_out: None,
                cognitive_mode: Some(CognitiveMode::Execute),
                recall_hits: vec![],
                patch_proposal_ids: vec![],
                stall_count: 0,
                failure_class: None,
                log_path: None,
                pgid: None,
                last_activity_at: None,
                execution_timeout_s: None,
                worktree_status: None,
            };
            store.insert_run(&r).unwrap();
            record_run_learning(&store, &cfg, &r);
        }

        let summary = build_hermes_summary(&store, &cfg);
        assert_eq!(summary.pending_proposals, 1);
        let prop = &summary.proposals[0];
        let applied = apply_patch_proposal(&store, &cfg, &prop.id, true).unwrap();
        assert_eq!(applied.status, "applied");
        assert!(tmp.path().join("steering").join(format!("{}.md", prop.id)).exists());

        let recall = recall_similar_runs(&store, "storage cargo wal lock", 3);
        assert!(!recall.is_empty());
    }

    #[test]
    fn filter_chit_chat_removes_boilerplate() {
        // Test various chit-chat patterns
        assert_eq!(filter_chit_chat("I'm ready to help"), None);
        assert_eq!(filter_chit_chat("I am ready to help"), None);
        assert_eq!(filter_chit_chat("There's no specific task yet"), None);
        assert_eq!(filter_chit_chat("There is no specific task"), None);
        assert_eq!(filter_chit_chat("How can I help you?"), None);
        assert_eq!(filter_chit_chat("What can I do for you?"), None);
        assert_eq!(filter_chit_chat("Awaiting your instructions"), None);
        assert_eq!(filter_chit_chat("Please provide more details"), None);
        assert_eq!(filter_chit_chat("Let me know what you need"), None);
        assert_eq!(filter_chit_chat("I'm here to help"), None);
        assert_eq!(filter_chit_chat("Happy to help!"), None);
        assert_eq!(filter_chit_chat("At your service"), None);
        assert_eq!(filter_chit_chat(""), None);
        assert_eq!(filter_chit_chat("   "), None);
        
        // Test that useful content passes through
        assert_eq!(filter_chit_chat("Fixed the bug by adding validation"), Some("Fixed the bug by adding validation".to_string()));
        assert_eq!(filter_chit_chat("Error: connection timeout"), Some("Error: connection timeout".to_string()));
        assert_eq!(filter_chit_chat("Build succeeded in 2.3s"), Some("Build succeeded in 2.3s".to_string()));
        assert_eq!(filter_chit_chat("  Test output with whitespace  "), Some("Test output with whitespace".to_string()));
    }

    #[test]
    fn recall_similar_runs_filters_chit_chat_from_stored() {
        let store = SqliteStore::open_in_memory().unwrap();
        
        // Insert runs with chit-chat summaries
        store.index_run_fts("run-1", "fix login bug", "debug_fix", "debug_fix", "pi:nim", "", "I'm ready to help").unwrap();
        store.index_run_fts("run-2", "fix login bug", "debug_fix", "debug_fix", "pi:nim", "", "There's no specific task yet").unwrap();
        store.index_run_fts("run-3", "fix login bug", "debug_fix", "debug_fix", "pi:nim", "", "Fixed login by adding OAuth").unwrap();
        store.index_run_fts("run-4", "fix login bug", "debug_fix", "debug_fix", "pi:nim", "auth_error", "Auth failed: token expired").unwrap();
        
        let hits = recall_similar_runs(&store, "fix login bug", 10);
        
        // Should only get runs 3 and 4 (useful content)
        assert_eq!(hits.len(), 2, "Expected 2 useful hits, got {}: {:?}", hits.len(), hits);
        assert!(hits.iter().any(|h| h.contains("run-3") && h.contains("Fixed login")));
        assert!(hits.iter().any(|h| h.contains("run-4") && h.contains("Auth failed")));
        assert!(!hits.iter().any(|h| h.contains("ready to help")));
        assert!(!hits.iter().any(|h| h.contains("no specific task")));
    }
}
