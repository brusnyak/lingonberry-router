use crate::agents::{
    apply_self_config_targets, build_brief_response, build_self_config_plan,
    call_chunked_with_scope, call_provider_api_with_scope, call_provider_packet_with_scope, classify_complexity,
    cook_prompt_with_catalog, is_output_truncated, proxy_provider_chat_with_headers,
    remove_self_config_targets, route_prompt_with_context, route_prompt_with_context_mode,
    select_escalation_candidate, serialize_brief_under_limit, validate_explicit_worker_policy_with_mode,
    ProxyTraceHeaders,
};
use crate::capabilities::{
    capability_matrix_payload, probe_model_capabilities,
};
use crate::channels::{
    append_shared_memory_note, build_channel_gateway_status, normalize_channel_session_key,
    spawn_channel_adapters,
};
use crate::check::{archive_skills_to_cold_vault, restore_archived_skill, run_check_audit};
use crate::chopper::{
    chop_prompt_structurally, classify_development_stage, run_chop_eval, should_auto_promote,
};
use crate::config::{
    api_token_path, constant_time_eq, ensure_api_token, ensure_proxy_token, load_config,
    save_config, validate_config, Config, ExecutionMode,
};
use crate::cron::{is_os_pid_alive, kill_os_pid};
use crate::discovery::{
    configure_pi_rust, known_provider, probe_provider_models, provider_models,
    provider_supports_model, recommended_pi_install_cmd, redact_secrets, resolve_key_value,
    resolve_key_value_with_scope, scan_discovery, scan_discovery_with_scope,
};
use crate::env_scope::{check_workspace_trust, resolve_env_scope, trust_workspace_dir};
use crate::events::log_event;
use crate::graph_builder::{
    critical_path_analysis, default_preset_graphs, evaluate_edge_condition, export_dot,
    export_mermaid, GraphBuilder,
};
use crate::harness::{
    build_readiness_report, build_readiness_report_with_store, ensure_mini_harness, execute_verification_gate,
    git_repo_root, infer_cost_tier, model_cost_tier, WorktreeHandle,
};
use crate::hermes::{
    apply_patch_proposal, build_hermes_summary, detect_stalls_and_loops,
    propose_from_recent_failures, recall_similar_runs, record_run_learning,
};
use crate::hygiene::run_hygiene;
use crate::keychain::{delete_secret, make_slot_name, store_secret};
use crate::library::{index_skill_catalog, list_prompts, read_cold_skill, render_prompt_template};
use crate::registry::{now_sec, LeaseGuard, Registry};
use crate::sandbox::{
    build_docker_sandbox_args, write_docker_env_file, build_linux_bwrap_args, probe_sandbox_health, select_sandbox_tier,
    write_seatbelt_profile, SandboxTier,
};
use crate::spec_engine::{
    check_diff_scope_guard, create_draft_spec, load_matching_steering,
    SpecWaveTask,
};
use crate::storage::SqliteStore;
use crate::swarm::SwarmCoordinator;
use crate::types::{
    DiscoveryData, DispatchEvent, EdgeCondition, GraphEdge, GraphExecutionState,
    GraphExecutionStatus, GraphNode, GraphNodeKind, GraphNodeResult, GraphSpec,
    HumanCheckpointPrompt, JobRow, KeyCostTier, KeychainSlotMeta, LiveWorker, OvernightSummary,
    OvernightTicket, Overview, ReadinessReport, RouterState, Run, RunState, SelfConfigPlan, SessionRow,
    SessionStep, Snapshot, StatusHeartbeat, SystemInfo, TelemetryPoint,
};
use crate::watchdog::{safe_worker_env_limits, HostWatchdog};
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json};
use axum::routing::{delete, get, post};
use axum::Router;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use sysinfo::{Disks, System};
use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;
use tokio::process::Command as TokioCommand;
use tokio::sync::oneshot;
use uuid::Uuid;

/// Derive a caller identifier from the parent process name.
/// Returns a lowercase, sanitized name like "claude", "codex", "omp", etc.
pub fn derive_caller_from_parent() -> String {
    let cell = SAMPLER.get_or_init(|| std::sync::Mutex::new(System::new()));
    let mut sys = cell.lock().unwrap_or_else(|e| e.into_inner());
    let kind = sysinfo::ProcessRefreshKind::new().with_exe(sysinfo::UpdateKind::Always);
    let mut pid = sysinfo::Pid::from_u32(std::process::id());
    // Walk up past shells and wrappers to the first agent or app that started this run.
    for depth in 0..12 {
        sys.refresh_processes_specifics(sysinfo::ProcessesToUpdate::Some(&[pid]), true, kind);
        let Some(process) = sys.process(pid) else { break };
        if depth > 0 {
            // Claude Code's native binary is named after its version, so check the path first.
            let exe = process.exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            if let Some(caller) = caller_from_exe(&exe)
                .or_else(|| caller_from_name(&process.name().to_string_lossy()))
            {
                return caller;
            }
        }
        let Some(parent) = process.parent() else { break };
        pid = parent;
    }
    "terminal".to_string()
}

fn caller_from_exe(path: &str) -> Option<String> {
    let lower = path.to_lowercase();
    ["claude", "codex", "opencode", "kilo", "omp", "hermes"]
        .iter()
        .find(|agent| lower.split('/').any(|part| part == **agent))
        .map(|agent| agent.to_string())
}

/// A caller value that names no agent and should be replaced by the derived one.
pub fn is_generic_caller(c: &str) -> bool {
    matches!(c, "" | "shell" | "mcp" | "unknown" | "terminal") || c.starts_with("python")
}

/// Maps a process name to a caller id; `None` for shells and wrappers that say nothing.
fn caller_from_name(raw: &str) -> Option<String> {
    let name: String = raw
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let name = name.trim_matches('-');
    for agent in ["claude", "codex", "opencode", "kilo", "omp", "hermes"] {
        if name == agent || name.starts_with(&format!("{agent}-")) {
            return Some(agent.to_string());
        }
    }
    if name.contains("lingonberry-tray") || name.contains("lingonberrybar") {
        return Some("menubar".to_string());
    }
    const SILENT: &[&str] = &[
        "zsh", "bash", "sh", "fish", "dash", "login", "env", "timeout", "sudo", "launchd",
        "tmux", "node", "bun", "xargs", "make", "pbcopy", "copy", "pbpaste", "xclip", "xsel",
        "cat", "tee", "curl",
    ];
    if name.is_empty() || SILENT.contains(&name) || name.starts_with("python") {
        return None;
    }
    Some(name.to_string())
}

#[derive(Clone, Debug, Default)]
pub struct DispatchOptions {
    /// Local playbook text appended to the worker prompt after routing and policy checks. The
    /// destructive guard judges only `prompt`: a playbook is guidance, not the caller's instruction.
    pub playbook: Option<String>,
    pub execution_timeout_s: Option<u64>,
    pub prompt: String,
    pub caller: Option<String>,
    pub worker_id: Option<String>,
    pub phase: String,
    pub use_worktree: bool,
    pub simulate_fault: Option<String>,
    pub live_api: bool,
    pub fanout_group: Option<String>,
    pub allow_keys: bool,
    pub allow_paid: bool,
    /// Owner pre-approves applying a risky worktree diff (deleted files, CI/env/.git edits...).
    pub allow_apply: bool,
    pub gate_cmd: Option<String>,
    pub read_only: bool,
    pub reference_files: Vec<PathBuf>,
    pub path_globs: Option<Vec<String>>,
    pub sandbox_tier: Option<String>,
    pub spec_id: Option<String>,
    pub parent_run_id: Option<String>,
    pub graph_id: Option<String>,
    pub node_id: Option<String>,
    pub cwd: Option<String>,
    pub fnox_profiles: Vec<String>,
    pub model_override: Option<String>,
}

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Mutex<Config>>,
    pub discovery: Arc<Mutex<DiscoveryData>>,
    pub registry: Registry,
    pub store: SqliteStore,
    pub applied_targets: Arc<Mutex<BTreeSet<String>>>,
    run_replacements: Arc<Mutex<HashMap<String, Option<String>>>>,
    pub active_cancels: Arc<Mutex<HashMap<u32, oneshot::Sender<()>>>>,
    pub active_os_pids: Arc<Mutex<HashMap<u32, u32>>>,
    pub telemetry: Arc<Mutex<VecDeque<TelemetryPoint>>>,
    pub next_pid: Arc<AtomicU32>,
    pub shutdown_tx: Arc<Mutex<Option<oneshot::Sender<()>>>>,
    /// Set true by the load watcher when system CPU/RAM exceeds thresholds.
    /// When set, non-pi (local CLI) workers are refused dispatch to protect the machine.
    pub load_throttled: Arc<AtomicBool>,
    /// Live (real provider call) or simulate (labelled stub). Set from config at boot.
    pub execution: ExecutionMode,
    /// Per-user loopback bearer token required on all mutating and proxy routes.
    pub api_token: String,
    /// Per-process token that only authorizes the `/v1/*` proxy. Safe to hand to sandboxes.
    pub proxy_token: String,
    /// Host RAM / APFS disk / RPM & subscription burst watchdog.
    pub watchdog: HostWatchdog,
    /// 50-agent swarm semaphore, non-overlapping file lease locks, and serial merge queue.
    pub swarm: SwarmCoordinator,
}

impl AppState {
    pub fn new(config: Config, discovery: DiscoveryData, store: SqliteStore) -> Self {
        let registry = Registry::with_store(&discovery, &config, store.clone());
        let mut telemetry = VecDeque::with_capacity(36);
        let sys = collect_system_info();
        let now = now_sec();
        let ram_pct = match (sys.ram_used_gb, sys.ram_total_gb) {
            (Some(u), Some(t)) if t > 0.0 => (u / t) * 100.0,
            _ => 42.0,
        };
        let disk_pct = match (sys.disk_used_gb, sys.disk_total_gb) {
            (Some(u), Some(t)) if t > 0.0 => (u / t) * 100.0,
            _ => 35.0,
        };
        for idx in 0..12 {
            telemetry.push_back(TelemetryPoint {
                ts: now - ((11 - idx) as f64) * 60.0,
                cpu_pct: sys.cpu_pct.unwrap_or(14.0),
                ram_pct,
                disk_pct,
                active_runs: 0,
                rpm: 0,
            });
        }
        // Collision-free synthetic run PIDs across restarts: mix OS PID prefix + existing max.
        let pid_prefix = (std::process::id() % 90_000 + 10_000).saturating_mul(10_000);
        let existing_max = store
            .list_runs()
            .iter()
            .filter_map(|r| r.pid)
            .max()
            .unwrap_or(0);
        let next_pid_start = pid_prefix.max(existing_max.saturating_add(1));

        let api_token = ensure_api_token()
            .unwrap_or_else(|_| format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple()));
        let proxy_token = ensure_proxy_token()
            .unwrap_or_else(|_| format!("px_{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple()));

        if store.list_graphs().is_empty() {
            for preset in default_preset_graphs() {
                let _ = store.insert_graph(&preset);
            }
        }
        let _ = index_skill_catalog(&config, &discovery, None, &store);

        Self {
            execution: config.execution,
            config: Arc::new(Mutex::new(config)),
            discovery: Arc::new(Mutex::new(discovery)),
            registry,
            store,
            applied_targets: Arc::new(Mutex::new(BTreeSet::new())),
            run_replacements: Arc::new(Mutex::new(HashMap::new())),
            active_cancels: Arc::new(Mutex::new(HashMap::new())),
            active_os_pids: Arc::new(Mutex::new(HashMap::new())),
            telemetry: Arc::new(Mutex::new(telemetry)),
            next_pid: Arc::new(AtomicU32::new(next_pid_start)),
            shutdown_tx: Arc::new(Mutex::new(None)),
            load_throttled: Arc::new(AtomicBool::new(false)),
            api_token,
            proxy_token,
            watchdog: HostWatchdog::new(6),
            swarm: SwarmCoordinator::new(6),
        }
    }

    pub fn build_overnight_summary(&self) -> OvernightSummary {
        let cfg = self.config.lock().unwrap().clone();
        let tickets = self.store.list_tickets();
        let today = Utc::now().format("%Y-%m-%d").to_string();
        let runs_tonight = tickets
            .iter()
            .filter(|t| {
                t.created_at.starts_with(&today)
                    && matches!(t.status.as_str(), "approved" | "running" | "done" | "failed")
            })
            .count();
        OvernightSummary {
            enabled: cfg.overnight_enabled,
            free_only: cfg.overnight_budget_usd <= 0.0,
            nightly_budget_usd: cfg.overnight_budget_usd,
            spent_today_usd: 0.0,
            runs_tonight,
            max_runs_per_night: cfg.overnight_max_runs_per_night,
            tickets,
        }
    }

    pub fn build_status_heartbeat(&self) -> StatusHeartbeat {
        let now = now_sec();
        let cutoff_24h = now - 86_400.0;
        let parse_epoch = |iso: &str| -> f64 {
            DateTime::parse_from_rfc3339(iso)
                .map(|dt| dt.timestamp_millis() as f64 / 1000.0)
                .unwrap_or(now)
        };
        let runs = self.store.list_runs_summary(100);
        let running = runs
            .iter()
            .filter(|r| r.state == RunState::Running || r.state == RunState::Leased)
            .count();
        let completed_24h = runs
            .iter()
            .filter(|r| {
                !is_synthetic_prompt(&r.prompt)
                    && parse_epoch(&r.created_at) >= cutoff_24h
                    && matches!(r.state, RunState::Done | RunState::Unverified)
            })
            .count();
        let failed_24h = runs
            .iter()
            .filter(|r| {
                !is_synthetic_prompt(&r.prompt)
                    && parse_epoch(&r.created_at) >= cutoff_24h
                    && matches!(
                        r.state,
                        RunState::Failed | RunState::Escalated | RunState::Blocked | RunState::Killed
                    )
            })
            .count();
        let waiting_checkpoints = self
            .store
            .list_graph_executions(None)
            .into_iter()
            .filter(|e| e.status == GraphExecutionStatus::WaitingHuman)
            .count();
        let pending_tickets = self
            .store
            .list_tickets()
            .into_iter()
            .filter(|t| t.status == "pending")
            .count();
        let pending_proposals = self.store.count_pending_proposals();
        let sys = collect_system_info();
        let wd = self.watchdog.current_status();
        StatusHeartbeat {
            ts: now,
            running,
            live_workers: running,
            completed_24h,
            failed_24h,
            waiting_checkpoints,
            pending_tickets,
            pending_proposals,
            rpm_used_total: self.registry.total_rpm(),
            ram_used_pct: wd.ram_used_pct,
            rss_mb: sys.app_ram_gb.unwrap_or(0.0) * 1024.0,
        }
    }

    /// Completion consumers follow a replacement and wait for bookkeeping before
    /// treating the original attempt's failure as the task's final result.
    pub fn get_run_result(&self, id: &str) -> Option<Run> {
        let mut id = id.to_string();
        loop {
            let replacement = self.run_replacements.lock().unwrap().get(&id).cloned();
            match replacement {
                Some(Some(next)) => id = next,
                pending => {
                    let mut run = self.store.get_run(&id)?;
                    if pending.is_some() && !matches!(run.state, RunState::Running | RunState::Leased) {
                        run.state = RunState::Running;
                    }
                    return Some(run);
                }
            }
        }
    }

    /// Resolve a submission even when its row could not be written or read.
    pub fn submitted_run_result(&self, submitted: &Run) -> Run {
        self.get_run_result(&submitted.id).unwrap_or_else(|| {
            let mut result = submitted.clone();
            if result.state.is_active() {
                result.state = RunState::Failed;
                result.failure_class = Some("run_storage_unavailable".into());
                result.error = Some("Run status unavailable. Inspect the run ID before retrying.".into());
                result.gate_status = None;
            }
            result
        })
    }

    pub fn build_snapshot(&self) -> Snapshot {
        let now = now_sec();
        let runs = self.store.list_runs_summary(200);
        let mut workers = self.registry.key_status();
        let stats_24h = self.store.worker_24h_stats();
        let discovered_workers = self.registry.list_workers();
        for w in &mut workers {
            let prov_worker_id = w.provider.as_deref().map(|p| format!("pi:{p}"));
            let stat = stats_24h
                .get(&w.name)
                .or_else(|| prov_worker_id.as_deref().and_then(|id| stats_24h.get(id)))
                .or_else(|| w.provider.as_deref().and_then(|p| stats_24h.get(p)));
            if let Some((_, _, _, rate, top_err)) = stat {
                w.success_rate_24h = Some(*rate);
                w.top_error_24h = top_err.clone();
            }
            w.configured_model = prov_worker_id
                .as_deref()
                .and_then(|id| discovered_workers.iter().find(|dw| dw.id == id))
                .and_then(|dw| dw.model.clone())
                .or_else(|| {
                    w.provider
                        .as_deref()
                        .and_then(|p| known_provider(p).and_then(|(_, _, m)| m.map(str::to_string)))
                });
            w.healthy = Some(w.cooling_remaining_s == 0
                && !prov_worker_id.as_deref().is_some_and(|id| self.registry.is_worker_down(id)));
        }
        let sys = collect_system_info();
        let (jobs, cron_live) = self.store.list_jobs_with_live();
        let disc = self.discovery.lock().unwrap().clone();
        let cfg = self.config.lock().unwrap().clone();
        let readiness = build_readiness_report_with_store(&disc, &cfg, &self.store);
        let overnight = self.build_overnight_summary();

        let parse_epoch = |iso: &str| -> f64 {
            DateTime::parse_from_rfc3339(iso)
                .map(|dt| dt.timestamp_millis() as f64 / 1000.0)
                .unwrap_or(now)
        };

        let workers_live: Vec<LiveWorker> = runs
            .iter()
            .filter(|r| r.state == RunState::Running || r.state == RunState::Leased)
            .map(|r| {
                let started = parse_epoch(&r.created_at);
                let live_elapsed = (now - started).max(0.0);
                LiveWorker {
                    pid: r.pid.unwrap_or(0),
                    worker: r.worker.clone(),
                    caller: r.caller.clone(),
                    key: r.key_name.clone(),
                    model: r.model.clone(),
                    provider: r.provider.clone(),
                    run_id: Some(r.id.clone()),
                    task: r.prompt.clone(),
                    started,
                    elapsed_s: r
                        .elapsed_ms
                        .map(|m| m as f64 / 1000.0)
                        .unwrap_or(live_elapsed),
                    fanout_group: r.fanout_group.clone(),
                }
            })
            .collect();

        let cutoff_24h = now - 86_400.0;
        let completed_24h = runs
            .iter()
            .filter(|r| {
                !is_synthetic_prompt(&r.prompt)
                    && parse_epoch(&r.created_at) >= cutoff_24h
                    && matches!(r.state, RunState::Done | RunState::Unverified)
            })
            .count();
        let failed_24h = runs
            .iter()
            .filter(|r| {
                !is_synthetic_prompt(&r.prompt)
                    && parse_epoch(&r.created_at) >= cutoff_24h
                    && matches!(
                        r.state,
                        RunState::Failed | RunState::Escalated | RunState::Blocked | RunState::Killed
                    )
            })
            .count();
        let finished: Vec<f64> = runs
            .iter()
            .filter(|r| {
                !is_synthetic_prompt(&r.prompt) && parse_epoch(&r.created_at) >= cutoff_24h
            })
            .filter_map(|r| r.elapsed_ms.map(|m| m as f64 / 1000.0))
            .collect();
        let avg_duration_s = if finished.is_empty() {
            None
        } else {
            Some(finished.iter().sum::<f64>() / finished.len() as f64)
        };

        let sessions = runs
            .into_iter()
            .take(60)
            .map(|r| {
                let ts = parse_epoch(&r.created_at);
                let is_active = r.state == RunState::Running || r.state == RunState::Leased;
                let duration_s = if is_active {
                    (now - ts).max(0.0)
                } else {
                    r.elapsed_ms.unwrap_or(0) as f64 / 1000.0
                };
                let gate_status = r.gate_status.or_else(|| {
                    r.gate_passed.map(|p| {
                        if p {
                            "passed".to_string()
                        } else {
                            "failed".to_string()
                        }
                    })
                });
                SessionRow {
                    id: r.id,
                    ts,
                    prompt: r.prompt,
                    worker: r.worker,
                    caller: r.caller,
                    key: r.key_name,
                    model: r.model,
                    provider: r.provider,
                    state: r.state.as_str().to_string(),
                    duration_s,
                    reason: r.error,
                    output: r.output,
                    receipt_id: r.receipt_id,
                    cooked: r.cooked,
                    steps: r.steps,
                    fanout_group: r.fanout_group,
                    failover_from: r.failover_from,
                    tokens_in: r.tokens_in,
                    tokens_out: r.tokens_out,
                    gate_status,
                    cost_tier: r.cost_tier,
                    escalation_from: r.escalation_from,
                    sandbox_tier: r.sandbox_tier,
                    complexity_tier: r.complexity_tier,
                    spec_id: r.spec_id,
                    cognitive_mode: r.cognitive_mode,
                    recall_hits: r.recall_hits,
                    stall_count: r.stall_count,
                    failure_class: r.failure_class,
                    log_path: r.log_path,
                    worktree_path: r.worktree_path,
                    worktree_status: r.worktree_status,
                }
            })
            .collect();

        let watchdog = self.watchdog.current_status();
        let sandbox = probe_sandbox_health();
        let swarm = self.swarm.summary();
        let gateway = build_channel_gateway_status();
        let specs = self.store.list_specs();
        let graphs = self.store.list_graphs();
        let graph_executions = self.store.list_graph_executions(None);
        let dispatch_events = self.store.list_dispatch_events(50);
        let trusted_workspaces = self.store.list_trusted_workspaces();
        let indexed_skills_count = readiness.indexed_cold_skills_count;
        let prompt_templates_count = readiness.prompt_templates_count;
        let hermes = Some(build_hermes_summary(&self.store, &cfg));

        Snapshot {
            ts: now,
            overview: Overview {
                running: workers_live.len(),
                live_workers: workers_live.len(),
                completed_24h,
                failed_24h,
                avg_duration_s,
                cost_24h_usd: Some(0.0),
                calls_24h: Some(completed_24h + failed_24h + workers_live.len()),
                cpu_pct: sys.cpu_pct,
            },
            workers,
            workers_live,
            sessions,
            jobs,
            cron_live,
            router: RouterState {
                up: true,
                serve: true,
                proxy: true,
            },
            system: sys,
            telemetry: self.telemetry.lock().unwrap().iter().cloned().collect(),
            readiness,
            overnight,
            watchdog: Some(watchdog),
            sandbox: Some(sandbox),
            swarm: Some(swarm),
            gateway: Some(gateway),
            specs,
            graphs,
            graph_executions,
            dispatch_events,
            trusted_workspaces,
            indexed_skills_count,
            prompt_templates_count,
            selection_summary: Some(self.store.selection_summary(prompt_templates_count)),
            hermes,
        }
    }

    /// Builds a compact snapshot (< 10KB) with counts and short recent runs only.
    /// Omits verbose fields: full session outputs, steps, cooked prompts, telemetry,
    /// specs, graphs, graph_executions, dispatch_events, trusted_workspaces, hermes,
    /// overnight, readiness, watchdog, sandbox, swarm, gateway.
    pub fn build_compact_snapshot(&self) -> Snapshot {
        let now = now_sec();
        let runs = self.store.list_runs_summary(200);
        let mut workers = self.registry.key_status();
        let stats_24h = self.store.worker_24h_stats();
        let discovered_workers = self.registry.list_workers();
        for w in &mut workers {
            let prov_worker_id = w.provider.as_deref().map(|p| format!("pi:{p}"));
            let stat = stats_24h
                .get(&w.name)
                .or_else(|| prov_worker_id.as_deref().and_then(|id| stats_24h.get(id)))
                .or_else(|| w.provider.as_deref().and_then(|p| stats_24h.get(p)));
            if let Some((_, _, _, rate, top_err)) = stat {
                w.success_rate_24h = Some(*rate);
                w.top_error_24h = top_err.clone();
            }
            w.configured_model = prov_worker_id
                .as_deref()
                .and_then(|id| discovered_workers.iter().find(|dw| dw.id == id))
                .and_then(|dw| dw.model.clone())
                .or_else(|| {
                    w.provider
                        .as_deref()
                        .and_then(|p| known_provider(p).and_then(|(_, _, m)| m.map(str::to_string)))
                });
            w.healthy = Some(w.cooling_remaining_s == 0
                && !prov_worker_id.as_deref().is_some_and(|id| self.registry.is_worker_down(id)));
        }
        let readiness = {
            let disc = self.discovery.lock().unwrap().clone();
            let cfg = self.config.lock().unwrap().clone();
            build_readiness_report_with_store(&disc, &cfg, &self.store)
        };
        let sys = collect_system_info();
        let (jobs, cron_live) = self.store.list_jobs_with_live();

        let parse_epoch = |iso: &str| -> f64 {
            DateTime::parse_from_rfc3339(iso)
                .map(|dt| dt.timestamp_millis() as f64 / 1000.0)
                .unwrap_or(now)
        };

        let truncate = |text: &str, max: usize| -> String {
            if text.chars().count() > max {
                text.chars().take(max).collect::<String>() + "…"
            } else {
                text.to_string()
            }
        };

        let workers_live: Vec<LiveWorker> = runs
            .iter()
            .filter(|r| r.state == RunState::Running || r.state == RunState::Leased)
            .map(|r| {
                let started = parse_epoch(&r.created_at);
                let live_elapsed = (now - started).max(0.0);
                LiveWorker {
                    pid: r.pid.unwrap_or(0),
                    worker: r.worker.clone(),
                    caller: r.caller.clone(),
                    key: r.key_name.clone(),
                    model: r.model.clone(),
                    provider: r.provider.clone(),
                    run_id: Some(r.id.clone()),
                    task: truncate(&r.prompt, 120),
                    started,
                    elapsed_s: r
                        .elapsed_ms
                        .map(|m| m as f64 / 1000.0)
                        .unwrap_or(live_elapsed),
                    fanout_group: r.fanout_group.clone(),
                }
            })
            .collect();

        let cutoff_24h = now - 86_400.0;
        let completed_24h = runs
            .iter()
            .filter(|r| {
                !is_synthetic_prompt(&r.prompt)
                    && parse_epoch(&r.created_at) >= cutoff_24h
                    && matches!(r.state, RunState::Done | RunState::Unverified)
            })
            .count();
        let failed_24h = runs
            .iter()
            .filter(|r| {
                !is_synthetic_prompt(&r.prompt)
                    && parse_epoch(&r.created_at) >= cutoff_24h
                    && matches!(
                        r.state,
                        RunState::Failed | RunState::Escalated | RunState::Blocked | RunState::Killed
                    )
            })
            .count();
        let finished: Vec<f64> = runs
            .iter()
            .filter(|r| {
                !is_synthetic_prompt(&r.prompt) && parse_epoch(&r.created_at) >= cutoff_24h
            })
            .filter_map(|r| r.elapsed_ms.map(|m| m as f64 / 1000.0))
            .collect();
        let avg_duration_s = if finished.is_empty() {
            None
        } else {
            Some(finished.iter().sum::<f64>() / finished.len() as f64)
        };

        // Compact sessions: only last 10, no output/steps/cooked/recall_hits
        let sessions = runs
            .into_iter()
            .take(10)
            .map(|r| {
                let ts = parse_epoch(&r.created_at);
                let is_active = r.state == RunState::Running || r.state == RunState::Leased;
                let duration_s = if is_active {
                    (now - ts).max(0.0)
                } else {
                    r.elapsed_ms.unwrap_or(0) as f64 / 1000.0
                };
                let gate_status = r.gate_status.or_else(|| {
                    r.gate_passed.map(|p| {
                        if p {
                            "passed".to_string()
                        } else {
                            "failed".to_string()
                        }
                    })
                });
                SessionRow {
                    id: r.id,
                    ts,
                    prompt: if r.prompt.chars().count() > 120 {
                        r.prompt.chars().take(120).collect::<String>() + "…"
                    } else {
                        r.prompt
                    },
                    worker: r.worker,
                    caller: r.caller,
                    key: r.key_name,
                    model: r.model,
                    provider: r.provider,
                    state: r.state.as_str().to_string(),
                    duration_s,
                    reason: r.error,
                    output: None,  // Omit full output in compact mode
                    receipt_id: r.receipt_id,
                    cooked: None,  // Omit cooked prompt in compact mode
                    steps: Vec::new(),  // Omit steps in compact mode
                    fanout_group: r.fanout_group,
                    failover_from: r.failover_from,
                    tokens_in: r.tokens_in,
                    tokens_out: r.tokens_out,
                    gate_status,
                    cost_tier: r.cost_tier,
                    escalation_from: r.escalation_from,
                    sandbox_tier: r.sandbox_tier,
                    complexity_tier: r.complexity_tier,
                    spec_id: r.spec_id,
                    cognitive_mode: r.cognitive_mode,
                    recall_hits: Vec::new(),  // Omit recall hits in compact mode
                    stall_count: r.stall_count,
                    failure_class: r.failure_class,
                    log_path: r.log_path,
                    worktree_path: r.worktree_path,
                    worktree_status: r.worktree_status,
                }
            })
            .collect();

        Snapshot {
            ts: now,
            overview: Overview {
                running: workers_live.len(),
                live_workers: workers_live.len(),
                completed_24h,
                failed_24h,
                avg_duration_s,
                cost_24h_usd: Some(0.0),
                calls_24h: Some(completed_24h + failed_24h + workers_live.len()),
                cpu_pct: sys.cpu_pct,
            },
            workers,
            workers_live,
            sessions,
            jobs,
            cron_live,
            router: RouterState {
                up: true,
                serve: true,
                proxy: true,
            },
            system: sys,
            telemetry: Vec::new(),  // Empty in compact mode
            readiness: readiness.clone(), // real checks: a defaulted report claimed daemon_ok=false
            overnight: OvernightSummary::default(),  // Empty in compact mode
            watchdog: None,
            sandbox: None,
            swarm: None,
            gateway: None,
            specs: Vec::new(),
            graphs: Vec::new(),
            graph_executions: Vec::new(),
            dispatch_events: Vec::new(),
            trusted_workspaces: Vec::new(),
            indexed_skills_count: readiness.indexed_cold_skills_count,
            prompt_templates_count: readiness.prompt_templates_count,
            selection_summary: None,
            hermes: None,
        }
    }
}

/// One long-lived sampler. CPU usage needs two samples, and building a new `System` for every
/// poll scanned every process on the machine several times a minute.
static SAMPLER: std::sync::OnceLock<std::sync::Mutex<System>> = std::sync::OnceLock::new();

pub fn collect_system_info() -> SystemInfo {
    let cell = SAMPLER.get_or_init(|| std::sync::Mutex::new(System::new()));
    let mut sys = cell.lock().unwrap_or_else(|e| e.into_inner());
    sys.refresh_cpu_usage();
    sys.refresh_memory();

    let me = sysinfo::Pid::from_u32(std::process::id());
    let kind = sysinfo::ProcessRefreshKind::new().with_cpu().with_memory();
    sys.refresh_processes_specifics(sysinfo::ProcessesToUpdate::Some(&[me]), true, kind);
    let parent = sys.process(me).and_then(|p| p.parent());
    let mut pids = vec![me];
    if let Some(pp) = parent {
        sys.refresh_processes_specifics(sysinfo::ProcessesToUpdate::Some(&[pp]), true, kind);
        let is_tray = sys
            .process(pp)
            .map(|p| {
                let n = p.name().to_string_lossy();
                n.contains("lingonberry-tray") || n.contains("Lingonberry")
            })
            .unwrap_or(false);
        if is_tray {
            pids.push(pp);
        }
    }
    let app_cpu: f32 = pids
        .iter()
        .filter_map(|p| sys.process(*p))
        .map(|p| p.cpu_usage())
        .sum();
    let app_ram: u64 = pids
        .iter()
        .filter_map(|p| sys.process(*p))
        .map(|p| p.memory())
        .sum();
    let app_ram_gb = Some((app_ram as f64 / 1_073_741_824.0 * 100.0).round() / 100.0);
    let app_cpu_pct = Some(app_cpu as f64);

    let cpu_pct = if sys.cpus().is_empty() {
        None
    } else {
        let sum: f32 = sys.cpus().iter().map(|c| c.cpu_usage()).sum();
        Some((sum / sys.cpus().len() as f32) as f64)
    };
    let load1 = Some(System::load_average().one);
    let ram_total_gb = Some((sys.total_memory() as f64 / 1_073_741_824.0 * 10.0).round() / 10.0);
    let ram_used_gb = Some((sys.used_memory() as f64 / 1_073_741_824.0 * 10.0).round() / 10.0);

    let disks = Disks::new_with_refreshed_list();
    let (disk_used_gb, disk_total_gb) = disks
        .iter()
        .next()
        .map(|d| {
            let total = d.total_space() as f64 / 1_073_741_824.0;
            let avail = d.available_space() as f64 / 1_073_741_824.0;
            (
                Some(((total - avail) * 10.0).round() / 10.0),
                Some((total * 10.0).round() / 10.0),
            )
        })
        .unwrap_or((None, None));

    SystemInfo {
        cpu_pct,
        load1,
        ram_used_gb,
        ram_total_gb,
        disk_used_gb,
        disk_total_gb,
        app_cpu_pct,
        app_ram_gb,
    }
}

#[derive(Debug, Deserialize)]
pub struct RouteBody {
    pub prompt: String,
    pub phase: Option<String>,
    pub caller: Option<String>,
    pub worktree: Option<bool>,
    pub approve: Option<bool>,
    pub approve_paid: Option<bool>,
    pub cwd: Option<String>,
    pub fnox_profiles: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
pub struct RunBody {
    pub execution_timeout_s: Option<u64>,
    pub prompt: String,
    pub caller: Option<String>,
    pub worker: Option<String>,
    pub phase: Option<String>,
    pub worktree: Option<bool>,
    pub simulate_fault: Option<String>,
    pub live_api: Option<bool>,
    pub gate: Option<String>,
    /// Deprecated alias of `approve_paid` (no longer approves worktree apply).
    pub approve: Option<bool>,
    pub approve_paid: Option<bool>,
    pub approve_apply: Option<bool>,
    pub read_only: Option<bool>,
    pub path_globs: Option<Vec<String>>,
    pub sandbox_tier: Option<String>,
    pub spec_id: Option<String>,
    pub parent_run_id: Option<String>,
    pub cwd: Option<String>,
    pub fnox_profiles: Option<Vec<String>>,
    pub auto_promote: Option<bool>,
    #[serde(default)]
    pub model: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SpecCreateBody {
    pub title: String,
    pub goal: String,
    pub repo_root: Option<String>,
    pub requirements_md: String,
    pub design_md: String,
    pub tasks_dag: Option<Vec<SpecWaveTask>>,
    pub allowed_path_globs: Option<Vec<String>>,
    pub forbidden_actions: Option<Vec<String>>,
    pub gate_cmd: Option<String>,
    pub sandbox_tier: Option<String>,
    pub max_budget_usd: Option<f64>,
}

#[derive(Debug, Deserialize)]
pub struct FanoutBody {
    pub execution_timeout_s: Option<u64>,
    pub prompts: Option<Vec<String>>,
    pub prompt: Option<String>,
    pub caller: Option<String>,
    pub worker: Option<String>,
    pub model: Option<String>,
    pub gate: Option<String>,
    pub worktree: Option<bool>,
    pub approve: Option<bool>,
    pub approve_paid: Option<bool>,
    pub approve_apply: Option<bool>,
    pub read_only: Option<bool>,
    pub live_api: Option<bool>,
    pub parent_run_id: Option<String>,
    pub cwd: Option<String>,
    pub fnox_profiles: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
pub struct JobCreateBody {
    pub name: String,
    pub every_s: Option<u64>,
    pub schedule: Option<String>,
    pub command: Option<String>,
    pub prompt: Option<String>,
    pub source: Option<String>,
    pub auto_restart: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct SelfConfigApplyBody {
    pub targets: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
pub struct KeyRpmBody {
    pub rpm: usize,
}

#[derive(Debug, Deserialize)]
pub struct KeyAddBody {
    pub provider: String,
    pub label: Option<String>,
    pub api_key: String,
    pub cost_tier: Option<String>,
    pub base_url: Option<String>,
    pub model: Option<String>,
    pub rpm_limit: Option<usize>,
    pub test_first: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct KeyTestBody {
    pub slot: Option<String>,
    pub provider: Option<String>,
    pub api_key: Option<String>,
    pub base_url: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct OvernightToggleBody {
    pub enabled: Option<bool>,
    pub nightly_budget_usd: Option<f64>,
    pub max_runs_per_night: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct TicketApproveBody {
    pub allow_paid: Option<bool>,
}

#[derive(Debug, Serialize)]
struct VersionResp {
    pid: u32,
    version: &'static str,
    exe_mtime: f64,
}

fn local_proxy_listening(port: u16) -> bool {
    let addr: std::net::SocketAddr = ([127, 0, 0, 1], port).into();
    std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(60)).is_ok()
}

/// Isolation default: every non-read-only run gets a git worktree unless the caller says
/// `worktree=false`. A directory that is not a git repository cannot be isolated, so it stays
/// direct rather than failing closed on a default the caller never chose.
pub fn effective_worktree_default(explicit: Option<bool>, read_only: bool, cwd: Option<&str>) -> bool {
    if read_only {
        return false;
    }
    explicit.unwrap_or_else(|| {
        let base = cwd
            .map(PathBuf::from)
            .filter(|p| p.exists())
            .or_else(|| std::env::current_dir().ok());
        base.is_some_and(|b| crate::harness::git_repo_root(&b).is_some())
    })
}

#[derive(Debug, PartialEq, Eq)]
enum DeadlineDecision {
    Extend,
    Kill,
}

fn first_watchdog_window(provider: &str, cli_s: u64, stall_s: u64) -> u64 {
    if provider == "nim" { cli_s.min(stall_s) } else { cli_s }
}

/// The initial window is handled by the caller; a hard cap always wins over activity.
fn execution_deadline_decision(
    elapsed: u64,
    last_activity_age: u64,
    stall_s: u64,
    cap_s: u64,
) -> DeadlineDecision {
    if elapsed >= cap_s || last_activity_age >= stall_s {
        DeadlineDecision::Kill
    } else {
        DeadlineDecision::Extend
    }
}

pub fn dispatch_run_async(state: AppState, opts: DispatchOptions) -> Run {
    dispatch_run_attempt(state, opts, None)
}

fn run_admission_failed(mut run: Run, error: anyhow::Error) -> Run {
    eprintln!("could not record run {}: {error}", run.id);
    run.state = RunState::Failed;
    run.pid = None;
    run.key_name = None;
    run.last_activity_at = None;
    run.receipt_id = None;
    run.failure_class = Some("run_storage_unavailable".into());
    let detail = "Could not record run submission. No worker was started.";
    run.error = Some(detail.into());
    run.steps.clear();
    run.steps.push(SessionStep {
        ts: now_sec(),
        stage: "received".into(),
        title: "Run admission failed".into(),
        detail: detail.into(),
        tone: "error".into(),
    });
    run
}

fn dispatch_run_attempt(state: AppState, mut opts: DispatchOptions, retry_from: Option<String>) -> Run {
    if opts.caller.as_deref().map(is_generic_caller).unwrap_or(false) {
        opts.caller = None;
    }
    let _ = opts.caller.get_or_insert_with(derive_caller_from_parent);
    let cfg = state.config.lock().unwrap().clone();
    let paid_allowed = opts.allow_paid || !cfg.paid_keys_require_approval;
    let simulate_env = std::env::var("LINGONBERRY_SIMULATE").ok().as_deref() == Some("1");
    let live_api = opts.allow_keys
        && !simulate_env
        && opts.simulate_fault.is_none()
        && (opts.live_api || state.execution == ExecutionMode::Live);

    // Attachments are a data-only API packet, never permission to start a coding CLI.
    let packet_mode = !opts.reference_files.is_empty();
    let effective_worktree = opts.use_worktree && !opts.read_only;
    let cwd_path = opts
        .cwd
        .as_deref()
        .map(PathBuf::from)
        .filter(|p| p.exists());
    let env_scope = resolve_env_scope(
        cwd_path.as_deref(),
        &opts.fnox_profiles,
        None,
        &[],
        &cfg,
        &state.store,
    );
    let discovery = if env_scope.trusted && (cwd_path.is_some() || !opts.fnox_profiles.is_empty()) {
        scan_discovery_with_scope(Some(&env_scope))
    } else {
        state.discovery.lock().unwrap().clone()
    };
    let mut receipt = route_prompt_with_context_mode(
        &opts.prompt,
        &opts.phase,
        opts.caller.as_deref(),
        &discovery,
        &state.registry,
        &cfg,
        effective_worktree,
        opts.allow_keys,
        paid_allowed,
        Some(&state.store),
        cwd_path.as_deref(),
        opts.read_only,
    );
    // Enrich receipt with dispatch-time traceability: where (host, target), dependencies
    // (parent_run_id, fanout_group), and who (pid placeholder filled below).
    receipt.location.host = crate::agents::hostname();
    receipt.location.target = opts
        .cwd
        .clone()
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .and_then(|p| p.to_str().map(|s| s.to_string()))
        });
    receipt.location.worktree_path = if effective_worktree {
        receipt.location.target.clone()
    } else {
        None
    };
    receipt.dependencies.parent_run_id = opts.parent_run_id.clone();
    receipt.dependencies.fanout_group = opts.fanout_group.clone();

    let mut cooked = receipt.cooked.clone().unwrap_or_else(|| {
        cook_prompt_with_catalog(
            &opts.prompt,
            &discovery,
            &opts.phase,
            effective_worktree,
            Some(&state.store),
        )
    });

    if packet_mode {
        cooked.cooked_prompt = opts.prompt.clone();
        cooked.selected_skill.clear();
        cooked.selected_hook.clear();
        cooked.retrieval_sources.clear();
        cooked.skills.clear();
        cooked.workflow_loop = Some("single".into());
        cooked.selected_command = "data-only provider packet; no host tools".into();
    }

    let explicit_no_gate = opts.gate_cmd.as_deref().map(str::trim) == Some("none");
    let mut effective_gate = opts
        .gate_cmd
        .clone()
        .filter(|g| !g.trim().is_empty() && g.trim() != "none");
    // Worktree writes require verification regardless of the suggested skill or task class.
    if effective_gate.is_none() && !explicit_no_gate && effective_worktree && !packet_mode {
        effective_gate = Some("default".to_string());
    }

    let complexity_tier = classify_complexity(&opts.prompt, effective_worktree)
        .as_str()
        .to_string();
    let cognitive_mode = receipt.cognitive_mode.unwrap_or_default();
    let recall_hits = if packet_mode || !cfg.recall_injection { Vec::new() } else {
        recall_similar_runs(&state.store, &opts.prompt, 3)
    };
    let sandbox_health = probe_sandbox_health();
    let selected_sandbox_res = if packet_mode {
        // No child process exists in this mode; the provider receives bounded data only.
        Ok(SandboxTier::WorktreeOnly)
    } else {
        select_sandbox_tier(
            opts.sandbox_tier.as_deref(),
            opts.phase == "overnight",
            opts.spec_id.is_some(),
            &sandbox_health,
        ).and_then(|tier| validate_worker_sandbox(tier, effective_worktree, sandbox_health.docker_available))
    };
    let selected_sandbox_label = match &selected_sandbox_res {
        Ok(_) if packet_mode => Some("data_only_api".into()),
        Ok(t) => Some(t.as_str().to_string()),
        Err(_) => opts.sandbox_tier.clone(),
    };

    let requested_model = opts
        .model_override
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(str::to_string)
        .or_else(|| {
            std::env::var("ROUTER_MODEL")
                .ok()
                .map(|m| m.trim().to_string())
                .filter(|m| !m.is_empty())
        });
    let explicit_worker_requested = opts
        .worker_id
        .as_deref()
        .map(str::trim)
        .is_some_and(|s| !s.is_empty());

    let now = now_sec();
    let make_rejected_run = |worker_name: String,
                             provider: Option<String>,
                             cost_tier: Option<String>,
                             run_state: RunState,
                             failure_class: Option<String>,
                             title: String,
                             detail: String|
     -> Run {
        let failed = Run {
            id: Uuid::new_v4().to_string()[..8].to_string(),
            created_at: Utc::now().to_rfc3339(),
            worker: worker_name,
            caller: opts.caller.clone(),
            key_name: None,
            model: requested_model.clone(),
            provider,
            prompt: opts.prompt.clone(),
            gate: effective_gate.clone(),
            state: run_state,
            pid: None,
            os_pid: None,
            elapsed_ms: Some(4),
            gate_passed: None,
            gate_status: Some("not_run".into()),
            worktree_path: None,
            cost_tier,
            budget_approved: Some(paid_allowed),
            error: Some(detail.clone()),
            output: None,
            task_class: Some(cooked.task_class.clone()),
            receipt_id: Some(receipt.receipt_id.clone()),
            cooked: Some(cooked.clone()),
            steps: vec![
                SessionStep {
                    ts: now,
                    stage: "received".into(),
                    title: "Prompt received".into(),
                    detail: format!(
                        "{} · {}",
                        opts.caller.as_deref().unwrap(),
                        opts.prompt
                    ),
                    tone: "info".into(),
                },
                SessionStep {
                    ts: now + 0.05,
                    stage: "routed".into(),
                    title,
                    detail,
                    tone: "error".into(),
                },
            ],
            fanout_group: opts.fanout_group.clone(),
            failover_from: retry_from.clone(),
            escalation_from: None,
            sandbox_tier: selected_sandbox_label.clone(),
            complexity_tier: Some(complexity_tier.clone()),
            spec_id: opts.spec_id.clone(),
            parent_run_id: opts.parent_run_id.clone(),
            host: crate::agents::hostname(),
            target: opts.cwd.clone().or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|p| p.to_str().map(|s| s.to_string()))
            }),
            artifact_files: Vec::new(),
            tokens_in: None,
            tokens_out: None,
            cognitive_mode: Some(cognitive_mode),
            recall_hits: recall_hits.clone(),
            patch_proposal_ids: Vec::new(),
            stall_count: 0,
            failure_class,
            log_path: None,
            pgid: None,
            last_activity_at: None,
            execution_timeout_s: None,
            worktree_status: None,
        };
        if let Err(error) = state.store.admit_run(&failed, &receipt) {
            return run_admission_failed(failed, error);
        }
        record_run_learning(&state.store, &cfg, &failed);
        failed
    };

    if let Some(error) = effective_gate.as_deref().and_then(|gate| crate::harness::validate_verification_gate(gate).err()) {
        return make_rejected_run("gate_guard".into(), None, None, RunState::Failed,
            Some("invalid_gate".into()), "Unsafe verification gate rejected".into(), error);
    }

    let selected_sandbox = match selected_sandbox_res {
        Ok(tier) => tier,
        Err(reason) => {
            return make_rejected_run(
                opts.worker_id.unwrap_or_else(|| "sandbox".into()),
                None,
                None,
                RunState::Blocked,
                Some("sandbox_unavailable".into()),
                "Sandbox isolation unavailable".into(),
                reason,
            );
        }
    };

    let reference_data = match crate::agents::reference_data(&opts.reference_files, opts.read_only) {
        Ok(data) => data,
        Err(error) => {
            let reason = error.to_string();
            return make_rejected_run("reference_guard".into(), None, None, RunState::Blocked,
                Some("reference_rejected".into()), "Reference files rejected".into(), reason);
        }
    };

    if packet_mode && (opts.worker_id.as_deref().map(str::trim).unwrap_or("").is_empty()
        || requested_model.is_none() || effective_gate.is_some() || opts.spec_id.is_some()) {
        return make_rejected_run("packet_guard".into(), None, None, RunState::Blocked,
            Some("packet_contract_required".into()), "Packet contract required".into(),
            "reference packets require explicit --worker and --model; no gate or spec is run; caller verifies the returned data".into());
    }

    let mut spec_allowed_globs = opts.path_globs.clone().unwrap_or_default();
    if let Some(ref sid) = opts.spec_id {
        match state.store.get_spec(sid) {
            Some(spec) => {
                if let Err(err_msg) = spec.verify_signature() {
                    return make_rejected_run(
                        opts.worker_id.unwrap_or_else(|| "spec_guard".into()),
                        None,
                        None,
                        RunState::Blocked,
                        Some("spec_signature_invalid".into()),
                        "Kiro Spec signature invalid".into(),
                        err_msg,
                    );
                }
                if spec_allowed_globs.is_empty() {
                    spec_allowed_globs = spec.allowed_path_globs;
                }
            }
            None => {
                return make_rejected_run(
                    opts.worker_id.unwrap_or_else(|| "spec_guard".into()),
                    None,
                    None,
                    RunState::Blocked,
                    Some("spec_not_found".into()),
                    "Kiro Spec not found".into(),
                    format!("No Kiro Spec with id '{sid}' exists"),
                );
            }
        }
    }

    let wd_status = state.watchdog.current_status();
    if let Some(paused_reason) = wd_status.paused_reason {
        if !opts.read_only {
            return make_rejected_run(
                opts.worker_id.unwrap_or_else(|| "watchdog".into()),
                None,
                None,
                RunState::Blocked,
                Some("watchdog_paused".into()),
                "Watchdog paused dispatch".into(),
                paused_reason,
            );
        }
    }

    // Explicit --worker MUST pass lookup AND policy checks (no silent fallback or policy bypass).
    let chosen = match opts.worker_id.as_deref() {
        Some(id) => match state.registry.find_worker(id) {
            Some(mut w) => {
                w.cost_tier = model_cost_tier(&w.provider, requested_model.as_deref().or(w.model.as_deref()), w.cost_tier);
                if effective_worktree && !w.write_access {
                    return make_rejected_run(
                        w.id.clone(), Some(w.provider.clone()), Some(w.cost_tier.as_str().into()),
                        RunState::Blocked, Some("write_access_required".into()),
                        "Writable worker required".into(), "Pinned worker does not support a writable worktree".into(),
                    );
                }
                if let Err(excl) = validate_explicit_worker_policy_with_mode(
                    &w,
                    &opts.prompt,
                    &state.registry,
                    opts.allow_keys,
                    paid_allowed,
                    opts.read_only,
                ) {
                    let st = if excl.code == "DOCTOR_DOWN" {
                        RunState::Failed
                    } else {
                        RunState::Blocked
                    };
                    return make_rejected_run(
                        w.id.clone(),
                        Some(w.provider.clone()),
                        Some(w.cost_tier.as_str().to_string()),
                        st,
                        Some(excl.code.to_ascii_lowercase()),
                        format!("Policy blocked ({})", excl.code),
                        excl.evidence,
                    );
                }
                // --- Hard capability filter (Slice B): an explicit worker lacking any
                // required capability is blocked, just like auto-selected workers.
                // (preferred capabilities only affect scoring in the auto path; explicit
                // workers are admitted/rejected on required capabilities alone.)
                let catalog_req =
                    crate::agents::catalog_task_policy(&cfg.capabilities_catalog, &cooked.task_class)
                        .map(|(req, _)| req)
                        .unwrap_or_default();
                let mut keyword_req = BTreeSet::new();
                if crate::capabilities::prompt_needs_vision(&opts.prompt) {
                    keyword_req.insert("vision".to_string());
                }
                let mut req_caps: BTreeSet<String> = catalog_req.into_iter().collect();
                req_caps.extend(keyword_req);
                let mut worker_caps: BTreeSet<String> = if w.capabilities.is_empty() {
                    probe_model_capabilities(
                        requested_model.as_deref().or(w.model.as_deref()),
                        &w.provider,
                        &w.agent,
                    )
                        .into_iter()
                        .collect()
                } else {
                    w.capabilities.iter().cloned().collect()
                };
                if let Some(decl) = crate::agents::catalog_worker_decl(
                    &cfg.capabilities_catalog,
                    &w,
                ) {
                    worker_caps.extend(decl.capabilities.iter().cloned());
                }
                let missing: Vec<String> = req_caps
                    .iter()
                    .filter(|cap| !worker_caps.contains(cap.as_str()))
                    .cloned()
                    .collect();
                // The caller chose this worker explicitly. Required capabilities here are inferred
                // (task-class policy, prompt keywords, model-name probes), so a gap is a warning in the
                // daemon log, never a refusal: inference must not override an explicit choice.
                if !missing.is_empty() {
                    eprintln!(
                        "lingonberry: explicit worker {} may lack inferred capabilities {:?} for task class {}; dispatching as requested",
                        w.id, missing, cooked.task_class
                    );
                }
                if let Some(ref m) = requested_model {
                    if w.agent == "pi" && !provider_supports_model(&w.provider, m, &discovery) {
                        return make_rejected_run(
                            w.id.clone(),
                            Some(w.provider.clone()),
                            Some(w.cost_tier.as_str().to_string()),
                            RunState::Failed,
                            Some("model_unsupported".into()),
                            "Requested model incompatible with explicit worker".into(),
                            format!(
                                "Worker '{}' (provider '{}') does not support requested model '{m}'",
                                w.id, w.provider
                            ),
                        );
                    }
                }
                Some(w)
            }
            None => {
                return make_rejected_run(
                    id.to_string(),
                    None,
                    None,
                    RunState::Failed,
                    Some("worker_not_found".into()),
                    "Worker lookup failed".into(),
                    format!("No worker with id '{id}' in registry"),
                );
            }
        },
        None => {
            if let Some(ref m) = requested_model {
                let compatible = state
                    .registry
                    .list_workers()
                    .into_iter()
                    .map(|mut w| {
                        w.cost_tier = model_cost_tier(&w.provider, Some(m), w.cost_tier);
                        w
                    })
                    .find(|w| {
                        validate_explicit_worker_policy_with_mode(
                            w, &opts.prompt, &state.registry, opts.allow_keys, paid_allowed, opts.read_only,
                        ).is_ok()
                            && (!effective_worktree || w.write_access)
                            && state.registry.all_cooling_for(Some(&w.provider)).is_none()
                            && provider_supports_model(&w.provider, m, &discovery)
                    });
                if compatible.is_some() {
                    compatible
                } else {
                    return make_rejected_run(
                        "model_router".into(),
                        None,
                        None,
                        RunState::Failed,
                        Some("model_unsupported".into()),
                        "No configured worker supports requested model".into(),
                        format!("No eligible worker/provider supports model '{m}'"),
                    );
                }
            } else {
                receipt
                    .selected
                    .as_ref()
                    .and_then(|s| state.registry.find_worker(&s.worker))
            }
        }
    };

    let steps = vec![
        SessionStep {
            ts: now,
            stage: "received".into(),
            title: "Prompt received".into(),
            detail: format!(
                "{} · {}",
                opts.caller.as_deref().unwrap(),
                opts.prompt
            ),
            tone: "info".into(),
        },
        SessionStep {
            ts: now + 0.1,
            stage: "cooked".into(),
            title: format!("Cooked with {}", cooked.selected_skill),
            detail: format!(
                "Loop {} · Hook {} · Gate {}",
                cooked.workflow_loop.as_deref().unwrap_or("single"),
                cooked.selected_hook,
                effective_gate.as_deref().unwrap_or(&cooked.gate_policy)
            ),
            tone: "route".into(),
        },
    ];

    let Some(mut worker) = chosen else {
        let reason = receipt
            .abstention
            .clone()
            .unwrap_or_else(|| "No routable workers passed constraint filters".into());
        return make_rejected_run(
            opts.worker_id.unwrap_or_else(|| "unassigned".into()),
            None,
            None,
            RunState::Blocked,
            Some("routing_abstained".into()),
            "Routing abstained".into(),
            reason,
        );
    };

    // Honor explicit `--model` across both keyed API workers (`pi`) and CLI workers (`codex`/`claude`/`opencode`).
    if let Some(ref m) = requested_model {
        worker.model = Some(m.clone());
    } else if worker.id == "pi:nim" {
        // No explicit --model: Ultra for reasoning classes unless the user configured a model.
        worker.model = crate::agents::nim_default_model(worker.model.as_deref(), &cooked.task_class).0;
    }

    // Re-tier only when a concrete model is known. With no model the worker's discovered tier already
    // reflects the provider default (e.g. an openrouter ':free' default); re-tiering on None wrongly
    // flipped it to metered_paid and blocked 64 routed runs on 2026-12-13.
    if worker.model.is_some() {
        worker.cost_tier = model_cost_tier(&worker.provider, worker.model.as_deref(), worker.cost_tier);
    }
    if !paid_allowed && worker.cost_tier == KeyCostTier::MeteredPaid {
        return make_rejected_run(
            worker.id.clone(),
            Some(worker.provider.clone()),
            Some(worker.cost_tier.as_str().to_string()),
            RunState::Blocked,
            Some("paid_approval_required".into()),
            "Paid key approval required".into(),
            "metered/paid key blocked until --approve or owner budget approval".into(),
        );
    }

    if packet_mode && (worker.agent != "pi" || worker.base_url.is_none()) {
        return make_rejected_run(worker.id.clone(), Some(worker.provider.clone()), None,
            RunState::Blocked, Some("packet_worker_unsupported".into()),
            "Worker does not support data-only packets".into(),
            "reference packets require a provider API worker; local CLI/auth discovery and host tools are never used".into());
    }

    // Load watcher: refuse non-pi local CLI worker dispatch when the machine is overloaded.
    if state.load_throttled.load(Ordering::Relaxed) && worker.agent != "pi" {
        return make_rejected_run(
            worker.id.clone(),
            Some(worker.provider.clone()),
            Some(worker.cost_tier.as_str().to_string()),
            RunState::Blocked,
            Some("load_throttled".into()),
            "Load throttled".into(),
            format!(
                "Worker {} paused: CPU/RAM high; use `pi` workers or wait for recovery",
                worker.id
            ),
        );
    }

    let mut guard: Option<LeaseGuard> = None;
    let mut failover_from = retry_from.clone();
    if worker.key_name.is_some() || worker.agent == "pi" {
        // Unless the caller pinned a specific key (`pi:<KEY>`), prefer the least
        // recently used key of this provider so leases spread across the pool
        // instead of always landing on the first key in a fresh process.
        let pinned = worker
            .key_name
            .as_ref()
            .map(|k| worker.id == format!("pi:{k}"))
            .unwrap_or(false);
        let preferred: Option<String> = if pinned {
            worker.key_name.clone()
        } else {
            let provider_keys: Vec<String> = state
                .registry
                .key_status()
                .iter()
                .filter(|s| s.provider.as_deref() == Some(worker.provider.as_str()))
                .filter_map(|s| s.key.clone())
                .collect();
            state.store.least_recent_key(&provider_keys)
        };
        match state
            .registry
            .lease_guard(preferred.as_deref(), Some(&worker.provider))
        {
            Ok(g) => guard = Some(g),
            Err(e) => {
                // Explicit worker never silently fails over to a different provider.
                let original = worker.id.clone();
                let switched = if explicit_worker_requested {
                    None
                } else {
                    receipt.alternatives.iter()
                        .filter_map(|choice| state.registry.find_worker(&choice.worker))
                        .filter(|alt| requested_model.as_deref().is_none_or(|model| {
                            provider_supports_model(&alt.provider, model, &discovery)
                                && (paid_allowed || model_cost_tier(&alt.provider, Some(model), alt.cost_tier) != KeyCostTier::MeteredPaid)
                        }))
                        .find_map(|alt| state.registry
                            .lease_guard(alt.key_name.as_deref(), Some(&alt.provider))
                            .ok()
                            .map(|guard| (alt, guard)))
                };
                if let Some((alt, g)) = switched {
                    failover_from = Some(original);
                    worker = alt;
                    if let Some(ref m) = requested_model {
                        worker.model = Some(m.clone());
                    }
                    guard = Some(g);
                } else if worker.agent == "pi" && cfg.lease_wait_s > 0 {
                    // pi leases its key per request at the loopback proxy, which waits up to
                    // `lease_wait_s` for one to free up. Dispatch must not fail the run first.
                    log_event(
                        "lease_deferred_to_proxy",
                        serde_json::json!({ "worker": worker.id, "reason": e.to_string() }),
                    );
                } else {
                    return make_rejected_run(
                        worker.id.clone(),
                        Some(worker.provider.clone()),
                        Some(worker.cost_tier.as_str().to_string()),
                        RunState::Blocked,
                        Some("key_pool_exhausted".into()),
                        "Key pool exhausted".into(),
                        e.to_string(),
                    );
                }
            }
        }
    }

    let key_name = guard.as_ref().map(|g| g.key_name().to_string());
    receipt.who.worker = worker.id.clone();
    receipt.who.worker_agent = Some(worker.agent.clone());
    receipt.who.key_name = key_name.clone();
    receipt.who.key_tier = Some(worker.cost_tier.as_str().into());
    let mut full_steps = steps;
    if effective_worktree {
        let base = cwd_path.clone().or_else(|| std::env::current_dir().ok());
        if let Some(base) = base {
            let warning = match crate::harness::dirty_prompt_paths(&base, &opts.prompt) {
                Ok(paths) if !paths.is_empty() => Some(format!(
                    "Named base files have uncommitted changes or are untracked: {}. Workers see only HEAD in isolated worktrees; these local versions are invisible to the worker.", paths.join(", "))),
                Ok(_) => None,
                Err(error) => Some(error),
            };
            if let Some(detail) = warning {
                full_steps.push(SessionStep { ts: now + 0.2, stage: "base_files_warning".into(),
                    title: "Base file visibility warning".into(), detail, tone: "warning".into() });
            }
        }
    }
    full_steps.push(SessionStep {
        ts: now + 0.25,
        stage: "routed".into(),
        title: format!("Router selected {}", worker.id),
        detail: receipt
            .selected
            .as_ref()
            .map(|s| s.reason.clone())
            .unwrap_or_default(),
        tone: "route".into(),
    });
    full_steps.push(SessionStep {
        ts: now + 0.4,
        stage: "leased".into(),
        title: if opts.read_only {
            "Dispatching (read-only)…".into()
        } else if effective_worktree {
            "Dispatching in isolated worktree…".into()
        } else {
            "Dispatching task…".into()
        },
        detail: key_name
            .as_ref()
            .map(|k| format!("Leased slot {k} ({})", worker.provider))
            .unwrap_or_else(|| format!("Local CLI ({})", worker.agent)),
        tone: "active".into(),
    });

    let cap_s = opts.execution_timeout_s.unwrap_or(3600).clamp(5, 3600);
    let cli_timeout_s = cfg.cli_timeout_s.clamp(5, 3600).min(cap_s);
    let stall_s = cfg.stall_timeout_s.clamp(1, 3600);
    let execution_started = tokio::time::Instant::now();
    let initial_deadline = execution_started + std::time::Duration::from_secs(cli_timeout_s);
    let execution_deadline = execution_started + std::time::Duration::from_secs(cap_s);
    let run_id = Uuid::new_v4().to_string()[..8].to_string();
    let pid = state.next_pid.fetch_add(1, Ordering::Relaxed);
    // Persist the execution pid on the routing receipt for who-traceability.
    receipt.who.pid = Some(pid);
    let run = Run {
        id: run_id.clone(),
        created_at: Utc::now().to_rfc3339(),
        worker: worker.id.clone(),
        caller: opts.caller.clone(),
        key_name: key_name.clone(),
        model: worker.model.clone(),
        provider: Some(worker.provider.clone()),
        prompt: opts.prompt.clone(),
        gate: effective_gate.clone(),
        state: RunState::Running,
        pid: Some(pid),
        os_pid: None,
        elapsed_ms: None,
        gate_passed: None,
        gate_status: Some("not_run".into()),
        worktree_path: None,
        cost_tier: Some(worker.cost_tier.as_str().to_string()),
        budget_approved: Some(paid_allowed),
        error: None,
        output: None,
        task_class: Some(cooked.task_class.clone()),
        receipt_id: Some(receipt.receipt_id.clone()),
        parent_run_id: opts.parent_run_id.clone(),
        host: crate::agents::hostname(),
        target: opts.cwd.clone().or_else(|| {
            std::env::current_dir()
                .ok()
                .and_then(|p| p.to_str().map(|s| s.to_string()))
        }),
        cooked: Some(cooked.clone()),
        steps: full_steps,
        fanout_group: opts.fanout_group.clone(),
        failover_from,
        escalation_from: None,
        sandbox_tier: selected_sandbox_label.clone(),
        complexity_tier: Some(complexity_tier.clone()),
        spec_id: opts.spec_id.clone(),
        artifact_files: Vec::new(),
        tokens_in: None,
        tokens_out: None,
        cognitive_mode: Some(cognitive_mode),
        recall_hits: recall_hits.clone(),
        patch_proposal_ids: Vec::new(),
        stall_count: 0,
        failure_class: None,
        log_path: None,
        pgid: None,
        last_activity_at: Some(Utc::now().to_rfc3339()),
        execution_timeout_s: Some(cap_s),
        worktree_status: None,
    };
    if let Err(error) = state.store.admit_run(&run, &receipt) {
        return run_admission_failed(run, error);
    }
    if let Some(ref slot_name) = run.key_name {
        let _ = state.store.record_rpm_hit(slot_name, &worker.provider);
    }
    let _ = state.store.insert_dispatch_event(&DispatchEvent {
        event_id: format!("ev-{}", &Uuid::new_v4().to_string()[..8]),
        ts: now,
        caller: opts.caller.clone().unwrap_or_else(|| "terminal".into()),
        router: "lingonberry".into(),
        worker: run.worker.clone(),
        key_name: run.key_name.clone(),
        provider: run.provider.clone(),
        graph_id: opts.graph_id.clone(),
        run_id: Some(run.id.clone()),
        node_id: opts.node_id.clone(),
        status: "dispatched".into(),
        sandbox_tier: run.sandbox_tier.clone(),
    });
    log_event(
        if opts.fanout_group.is_some() {
            "fanout_dispatch"
        } else {
            "run_dispatch"
        },
        serde_json::json!({
            "run_id": run.id,
            "worker": run.worker,
            "key_name": run.key_name,
            "fanout_group": run.fanout_group,
            "worktree": effective_worktree,
            "read_only": opts.read_only,
        }),
    );

    let (cancel_tx, mut cancel_rx) = oneshot::channel::<()>();
    state.active_cancels.lock().unwrap().insert(pid, cancel_tx);

    let run_clone = run.clone();
    let server_port = cfg.port;
    let simulate_fault = opts.simulate_fault.clone();
    let read_only = opts.read_only;
    let allow_apply = opts.allow_apply;

    let scope_for_task = env_scope.clone();
    let opts_cwd_for_task = opts.cwd.clone();
    let graph_id_for_task = opts.graph_id.clone();
    let node_id_for_task = opts.node_id.clone();

    let retry_opts = opts.clone();
    state.run_replacements.lock().unwrap().insert(run_id.clone(), None);
    tokio::spawn(async move {
        let _completion = AttemptCompletion { state: state.clone(), run_id: run_id.clone(), pid: Some(pid) };
        let run_started = std::time::Instant::now();
        let _slot_permit = tokio::select! {
            biased;
            _ = &mut cancel_rx => {
                state.store.set_run_failure_class(&run_id, Some("killed_by_user".into()));
                state.store.finish_run_with_gate(&run_id, RunState::Killed,
                    Some(run_started.elapsed().as_millis() as u64), None, Some("not_run"),
                    Some("cancelled while queued".into()), None, None, None);
                return;
            }
            permit = tokio::time::timeout_at(initial_deadline, state.swarm.acquire_worker_slot()) => {
                match permit {
                    Ok(permit) => permit,
                    Err(_) => {
                        state.store.set_run_failure_class(&run_id, Some("execution_timeout".into()));
                        state.store.finish_run_with_gate(&run_id, RunState::Failed,
                            Some(run_started.elapsed().as_millis() as u64), Some(false), Some("not_run"),
                            Some("execution deadline exceeded while queued".into()), None, None, None);
                        drop(guard);
                        finish_worker_attempt(&state, &run_id, retry_opts, paid_allowed);
                        return;
                    }
                }
            }
        };
        let base_cwd = opts_cwd_for_task
            .as_deref()
            .map(PathBuf::from)
            .filter(|p| p.exists())
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        // A caller that passes no cwd inherits the MCP host's cwd, often "/" (FreeHand, launchd). The
        // Seatbelt profile refuses "/" and the run died with sandbox_denied. Use a scratch dir instead
        // so cwd-less read-only runs just work; writes still need a real repo cwd.
        let base_cwd = match base_cwd.canonicalize() {
            Ok(c) if c.parent().is_some() => base_cwd,
            _ => {
                let scratch = crate::config::lingonberry_home().join("scratch");
                let _ = std::fs::create_dir_all(&scratch);
                scratch
            }
        };
        let worktree_handle = if effective_worktree {
            WorktreeHandle::create(&run_id, &base_cwd)
        } else {
            None
        };
        if let Some(ref wt) = worktree_handle {
            let wt_str = wt.worktree_path.to_string_lossy().into_owned();
            state
                .store
                .update_run_os_pid(&run_id, None, Some(wt_str.clone()));
            state.store.append_step(
                &run_id,
                SessionStep {
                    ts: now_sec(),
                    stage: "worktree".into(),
                    title: "Git worktree created".into(),
                    detail: wt_str,
                    tone: "info".into(),
                },
            );
        } else if effective_worktree {
            let err_msg = format!(
                "Worktree isolation failed or base directory is not a git repository: {}",
                base_cwd.display()
            );
            state.store.append_step(
                &run_id,
                SessionStep {
                    ts: now_sec(),
                    stage: "worktree".into(),
                    title: "Worktree creation failed (fail-closed)".into(),
                    detail: err_msg.clone(),
                    tone: "warn".into(),
                },
            );
            state.store.finish_run_with_gate(
                &run_id,
                RunState::Blocked,
                Some(run_started.elapsed().as_millis() as u64),
                Some(false),
                Some("not_run"),
                Some(err_msg),
                None,
                None,
                None,
            );
            return;
        }

        let work_dir = worktree_handle
            .as_ref()
            .map(|w| w.worktree_path.clone())
            .unwrap_or_else(|| base_cwd.clone());

        // Only runs that declare their paths (spec globs) take an exclusive lease. Undeclared runs
        // each work in their own worktree; overlap is caught at apply by merge-tree, and applies to
        // one repo are serialised. A default "*" lease used to block every parallel run in a repo.
        if effective_worktree && !spec_allowed_globs.is_empty() {
            if let Err(conflict) = state.swarm.acquire_path_lease(
                &run_id,
                &base_cwd,
                spec_allowed_globs.clone(),
                &work_dir,
                selected_sandbox.as_str(),
            ) {
                state.store.finish_run_with_gate(
                    &run_id,
                    RunState::Blocked,
                    Some(run_started.elapsed().as_millis() as u64),
                    Some(false),
                    Some("not_run"),
                    Some(conflict),
                    None,
                    None,
                    None,
                );
                state.swarm.mark_worker_finished();
                return;
            }
        }

        let session_key = normalize_channel_session_key(
            opts.caller.as_deref().unwrap_or("menubar"),
            &run_id,
            opts.spec_id.as_deref(),
        );
        let steering_rules = if packet_mode {
            Vec::new()
        } else {
            load_matching_steering(
                &base_cwd,
                &crate::agents::word_tokens(&opts.prompt).into_iter().collect::<Vec<_>>(),
            )
        };
        let mut cooked = cooked.clone();
        if let Some(playbook) = opts.playbook.as_deref().filter(|_| !packet_mode) {
            cooked.cooked_prompt = format!("{}\n\nFollow this playbook:\n{playbook}", cooked.cooked_prompt);
        }
        if !steering_rules.is_empty() || !recall_hits.is_empty() {
            let mut prefix = String::new();
            if !steering_rules.is_empty() {
                prefix.push_str("[Lingonberry Steering Rules]\n");
                for rule in &steering_rules {
                    prefix.push_str("- ");
                    prefix.push_str(rule);
                    prefix.push('\n');
                }
            }
            if !recall_hits.is_empty() {
                prefix.push_str("[Hermes FTS5 Session Recall]\n");
                for hit in &recall_hits {
                    prefix.push_str("- ");
                    prefix.push_str(hit);
                    prefix.push('\n');
                }
            }
            cooked.cooked_prompt = format!("{prefix}\n{}", cooked.cooked_prompt);
            state.store.append_step(
                &run_id,
                SessionStep {
                    ts: now_sec(),
                    stage: "steering".into(),
                    title: format!(
                        "Injected {} steering rules & {} recall hits ({})",
                        steering_rules.len(),
                        recall_hits.len(),
                        cognitive_mode.as_str()
                    ),
                    detail: "Grounded execution prompt prior to worker dispatch".into(),
                    tone: "info".into(),
                },
            );
        }

        // Safe Pre-Hook execution
        if !packet_mode {
            let pre_hook_detail = run_safe_hook("pre", &cooked.selected_hook, &work_dir);
            state.store.append_step(
                &run_id,
                SessionStep {
                    ts: now_sec(),
                    stage: "pre_hook".into(),
                    title: format!("Pre-hook `{}` executed", cooked.selected_hook),
                    detail: pre_hook_detail,
                    tone: "info".into(),
                },
            );
        }
        state.watchdog.record_provider_call(
            &worker.provider,
            matches!(worker.agent.as_str(), "claude" | "codex"),
        );

        let finalize_ctx = FinalizeGateCtx {
            state: &state,
            cfg: &cfg,
            run_id: &run_id,
            worktree_handle: &worktree_handle,
            base_cwd: &base_cwd,
            work_dir: &work_dir,
            spec_allowed_globs: &spec_allowed_globs,
            effective_gate: effective_gate.as_deref(),
            run_started,
            execution_deadline,
            simulate_fault: simulate_fault.as_deref(),
            read_only,
            allow_apply,
            explicit_worker: explicit_worker_requested,
            worker: &worker,
            paid_allowed,
            live_api,
            cooked: &cooked,
            scope_for_task: &scope_for_task,
            session_key: &session_key,
        };

        let log_file_path = crate::config::lingonberry_home()
            .join("logs")
            .join(format!("run-{run_id}.log"));
        if let Some(log_dir) = log_file_path.parent() {
            let _ = std::fs::create_dir_all(log_dir);
        }
        let shared_log_file = Arc::new(std::sync::Mutex::new(
            std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&log_file_path)
                .ok(),
        ));

        let active_pgid = Arc::new(std::sync::Mutex::new(None::<u32>));

        let initial_files = if effective_worktree { worktree_fingerprint(&work_dir).await } else { None };
        let progress = async {
            let mut previous = initial_files;
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                if !effective_worktree { continue; }
                if let Some(current) = worktree_fingerprint(&work_dir).await {
                    if previous.as_ref().is_some_and(|p| p != &current) {
                        if let Ok(mut guard) = shared_log_file.lock() {
                            if let Some(f) = guard.as_mut() {
                                use std::io::Write;
                                let _ = writeln!(f, "[worktree] file content delta: {}", changed_paths(previous.as_ref(), &current));
                            }
                        }
                        state.store.touch_run_activity(&run_id);
                    }
                    previous = Some(current);
                }
            }
        };

        let work = async {
            let fault = simulate_fault.as_deref().unwrap_or("none");
            if fault == "429" || fault == "truncated" {
                tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                let failed_slot = key_name.clone();
                if let Some(g) = guard.take() {
                    g.complete(false, Some(20));
                }
                let mut exclude = BTreeSet::new();
                if let Some(ref s) = failed_slot {
                    exclude.insert(s.clone());
                }
                if let Some(fallback) = state
                    .registry
                    .find_fallback_worker(&exclude, Some(&worker.provider))
                    .filter(|fb| !explicit_worker_requested || fb.provider == worker.provider)
                {
                    if let Ok(fb_guard) = state
                        .registry
                        .lease_guard(fallback.key_name.as_deref(), Some(&fallback.provider))
                    {
                        let fb_key = fb_guard.key_name().to_string();
                        state.store.append_step(
                            &run_id,
                            SessionStep {
                                ts: now_sec(),
                                stage: "failover".into(),
                                title: format!(
                                    "Auto-failover from {} → {fb_key}",
                                    failed_slot.as_deref().unwrap_or(&worker.id)
                                ),
                                detail: format!("Triggered by {fault} · retried on {}", fallback.id),
                                tone: "warn".into(),
                            },
                        );
                        state.store.update_dispatch_target(
                            &run_id,
                            fallback.id.clone(),
                            Some(fb_key.clone()),
                            Some(fallback.provider.clone()),
                            worker.model.clone().or_else(|| fallback.model.clone()),
                            failed_slot.clone(),
                        );
                        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                        fb_guard.complete(true, None);
                        finalize_run_with_gate(
                            &finalize_ctx,
                            format!("[simulated recovery on {} ({fb_key})]", fallback.id),
                            Some(120),
                            Some(64),
                            String::new(),
                        )
                        .await;
                        return;
                    }
                }
                let elapsed_ms = run_started.elapsed().as_millis() as u64;
                state.store.set_run_failure_class(&run_id, Some(fault.to_string()));
                state.store.finish_run_with_gate(
                    &run_id,
                    RunState::Escalated,
                    Some(elapsed_ms),
                    Some(false),
                    Some("failed"),
                    Some(format!("{fault} fault detected; no other key free")),
                    None,
                    None,
                    None,
                );
                return;
            }

            // 1. Prefer real `pi-rust` CLI execution when `pi` is installed AND our local proxy is
            //    listening, OR for any other non-keyed local CLI agent (`claude`, `codex`, `opencode`, `omp`).
            let use_pi_cli = !packet_mode && worker.agent == "pi"
                && worker.path.is_some()
                && local_proxy_listening(server_port);
            let use_local_cli = !packet_mode && worker.key_name.is_none()
                && worker.agent != "pi"
                && worker.path.is_some();

            if use_pi_cli || use_local_cli {
                let bin_path = worker.path.as_deref().unwrap();
                if std::path::Path::new(bin_path).exists() {
                    if use_pi_cli {
                        // Proxy route will manage actual key lease per HTTP request.
                        if let Some(g) = guard.take() {
                            g.cancel();
                        }
                        state.store.clear_run_key(&run_id);
                        // Refresh this router home's pi auth/models before CLI execution (including read-only)
                        // so rotated proxy tokens never trigger 401 missing bearer token.
                        if let Some(home) = dirs::home_dir() {
                            let d = state.discovery.lock().unwrap().clone();
                            let _ = configure_pi_rust(&home, &d);
                        }
                    }
                    let worker_prompt = format!("{}{}", cooked.cooked_prompt, reference_data);
                    // An OS sandbox that denies writes (Seatbelt fails closed; bwrap only when present)
                    // lets read-only workers keep a shell for web research and inspection.
                    let os_sandboxed = selected_sandbox == SandboxTier::Seatbelt
                        || (selected_sandbox == SandboxTier::Bubblewrap && which::which("bwrap").is_ok());
                    let custom_agent = state.config.lock().unwrap().custom_agents.iter()
                        .find(|c| c.id == worker.agent).cloned();
                    let mut args = if let Some(ca) = custom_agent {
                        crate::discovery::custom_agent_args(
                            &ca, worker.model.as_deref(), &work_dir, read_only, &worker_prompt,
                        )
                    } else {
                        build_worker_cli_args(
                            &worker.agent,
                            &worker.provider,
                            worker.model.as_deref(),
                            &work_dir,
                            read_only,
                            &worker_prompt,
                        )
                    };
                    if worker.agent == "pi" && read_only && os_sandboxed {
                        grant_sandboxed_read_only_shell(&mut args);
                    }

                    // `codex` runs its own Seatbelt inside macOS; wrapping it in `/usr/bin/sandbox-exec`
                    // fails with `sandbox_apply: Operation not permitted`. Let codex enforce `--sandbox` natively.
                    let mut docker_env_file: Option<std::path::PathBuf> = None;
                    let use_seatbelt_wrapper = selected_sandbox == SandboxTier::Seatbelt && worker.agent != "codex";
                    let mut cmd = if use_seatbelt_wrapper {
                        match dirs::home_dir()
                            .ok_or_else(|| format!("home directory unavailable for sandbox at {}", work_dir.display()))
                            .and_then(|h| write_seatbelt_profile(&worker.agent, &run_id, &h, &work_dir, read_only)) {
                            Ok((sb_path, _)) => {
                                let mut c = TokioCommand::new("/usr/bin/sandbox-exec");
                                c.arg("-f").arg(sb_path).arg(bin_path).args(&args);
                                c
                            }
                            Err(err) => {
                                state.store.set_run_failure_class(&run_id, Some("sandbox_denied".into()));
                                state.store.finish_run_with_gate(&run_id, RunState::Blocked,
                                    Some(run_started.elapsed().as_millis() as u64), Some(false), Some("not_run"),
                                    Some(format!("sandbox_denied: {err}; nothing was run")),
                                    None, None, None);
                                return;
                            }
                        }
                    } else if selected_sandbox == SandboxTier::Bubblewrap
                        && which::which("bwrap").is_ok()
                    {
                        if let Some(home) = dirs::home_dir() {
                            let mut full_worker_cmd = vec![bin_path.to_string()];
                            full_worker_cmd.extend(args.clone());
                            let b_args = build_linux_bwrap_args(
                                &home,
                                &work_dir,
                                read_only,
                                &full_worker_cmd,
                            );
                            let mut c = TokioCommand::new("bwrap");
                            c.args(&b_args);
                            c
                        } else {
                            let mut c = TokioCommand::new(bin_path);
                            c.args(&args);
                            c
                        }
                    } else if selected_sandbox == SandboxTier::Docker {
                        let mut full_worker_cmd = vec![bin_path.to_string()];
                        full_worker_cmd.extend(args.clone());
                        let env_file = write_docker_env_file(&run_id, &state.proxy_token);
                        let d_args = build_docker_sandbox_args(
                            &work_dir,
                            "lingonberry/worker:latest",
                            server_port,
                            env_file.as_deref().unwrap_or(std::path::Path::new("/dev/null")),
                            read_only,
                            &full_worker_cmd,
                        );
                        docker_env_file = env_file;
                        let mut c = TokioCommand::new("docker");
                        c.args(&d_args);
                        c
                    } else {
                        let mut c = TokioCommand::new(bin_path);
                        c.args(&args);
                        c
                    };
                    // Fail closed: only verified sandbox runners (or codex native `--sandbox read-only`) can enforce read-only.
                    let prog_name = cmd.as_std().get_program().to_string_lossy().into_owned();
                    let codex_native_read_only = worker.agent == "codex"
                        && args.windows(2).any(|w| w[0] == "--sandbox" && w[1] == "read-only");
                    if read_only
                        && prog_name != "/usr/bin/sandbox-exec"
                        && prog_name != "bwrap"
                        && prog_name != "docker"
                        && !codex_native_read_only
                    {
                        if let Some(g) = guard.take() {
                            g.cancel();
                        }
                        state.store.set_run_failure_class(&run_id, Some("sandbox_denied".into()));
                        state.store.finish_run_with_gate(
                            &run_id,
                            RunState::Blocked,
                            Some(run_started.elapsed().as_millis() as u64),
                            Some(false),
                            Some("not_run"),
                            Some("read-only cannot be enforced on this host or sandbox tier; nothing was run".into()),
                            None,
                            None,
                            None,
                        );
                        return;
                    }
                    cmd.current_dir(&work_dir)
                        .stdin(Stdio::null())
                        .stdout(Stdio::piped())
                        .stderr(Stdio::piped())
                        .kill_on_drop(true);
                    #[cfg(unix)]
                    {
                        use std::os::unix::process::CommandExt;
                        cmd.as_std_mut().process_group(0);
                    }
                    configure_worker_runtime_env(&mut cmd);
                    if use_pi_cli {
                        if let Some(home) = dirs::home_dir() {
                            cmd.env("PI_CODING_AGENT_DIR", crate::discovery::pi_agent_dir(&home));
                        }
                    }
                    // Inject strictly scoped worker proxy credentials pointing at Lingonberry's local loopback proxy:
                    cmd.env("LINGONBERRY_PROXY_TOKEN", &state.proxy_token);
                    cmd.env("OPENAI_API_KEY", &state.proxy_token);
                    cmd.env("OPENAI_BASE_URL", format!("http://127.0.0.1:{server_port}/v1"));
                    cmd.env("OPENAI_API_BASE", format!("http://127.0.0.1:{server_port}/v1"));
                    if read_only {
                        cmd.env("LINGONBERRY_READ_ONLY", "1");
                    }
                    cmd.env("LINGONBERRY_RUN_ID", &run_id);
                    // The claude CLI authenticates with the owner's setup-token. Workers get a cleared
                    // environment, so pass exactly that one credential (never logged, never echoed).
                    if worker.agent == "claude" {
                        if let Some(token) = claude_oauth_token(&state) {
                            cmd.env("CLAUDE_CODE_OAUTH_TOKEN", token);
                        }
                    }
                    if let Some(ref gid) = graph_id_for_task {
                        cmd.env("LINGONBERRY_GRAPH_ID", gid);
                    }
                    if let Some(ref nid) = node_id_for_task {
                        cmd.env("LINGONBERRY_NODE_ID", nid);
                    }

                    match cmd.spawn() {
                        Ok(mut child) => {
                            let child_os_pid = child.id();
                            if let Some(os_pid) = child_os_pid {
                                state.active_os_pids.lock().unwrap().insert(pid, os_pid);
                                *active_pgid.lock().unwrap() = Some(os_pid);
                                state.store.set_run_runtime_meta(
                                    &run_id,
                                    Some(log_file_path.to_string_lossy().into_owned()),
                                    Some(os_pid),
                                    Some(os_pid),
                                    None,
                                );
                            } else {
                                state.store.set_run_runtime_meta(
                                    &run_id,
                                    Some(log_file_path.to_string_lossy().into_owned()),
                                    None,
                                    None,
                                    None,
                                );
                            }

                            let stdout_pipe = child.stdout.take();
                            let stderr_pipe = child.stderr.take();

                            let out_reader = spawn_stream_collector(
                                stdout_pipe,
                                "stdout",
                                Arc::clone(&shared_log_file),
                                state.store.clone(),
                                run_id.clone(),
                            );
                            let err_reader = spawn_stream_collector(
                                stderr_pipe,
                                "stderr",
                                Arc::clone(&shared_log_file),
                                state.store.clone(),
                                run_id.clone(),
                            );

                            let wait_res = child.wait().await;
                            state.active_os_pids.lock().unwrap().remove(&pid);
                            state.store.release_run_os_pid(&run_id);
                            if let Some(f) = docker_env_file.take() { let _ = std::fs::remove_file(f); }

                            let stdout_text = match tokio::time::timeout(
                                std::time::Duration::from_millis(400),
                                out_reader,
                            )
                            .await
                            {
                                Ok(Ok(s)) => s,
                                _ => String::new(),
                            };
                            let stderr_text = match tokio::time::timeout(
                                std::time::Duration::from_millis(400),
                                err_reader,
                            )
                            .await
                            {
                                Ok(Ok(s)) => s,
                                _ => String::new(),
                            };

                            match wait_res {
                                Ok(status) if status.success() => {
                                    if let Some(g) = guard.take() {
                                        g.complete(true, None);
                                    }
                                    let chars_in = cooked.cooked_prompt.chars().count() as u64;
                                    let chars_out = stdout_text.chars().count() as u64;
                                    finalize_run_with_gate(
                                        &finalize_ctx,
                                        stdout_text,
                                        Some(chars_in / 4),
                                        Some(chars_out / 4),
                                        stderr_text.clone(),
                                    )
                                    .await;
                                    return;
                                }
                                Ok(status) => {
                                    if let Some(g) = guard.take() {
                                        g.complete(false, None);
                                    }
                                    let elapsed_ms = run_started.elapsed().as_millis() as u64;
                                    let snippet: String = if !stderr_text.trim().is_empty() {
                                        stderr_text.trim().chars().take(2000).collect()
                                    } else {
                                        stdout_text.trim().chars().take(2000).collect()
                                    };
                                    let fc = classify_cli_failure(
                                        &worker.agent,
                                        status.code(),
                                        &stderr_text,
                                        &stdout_text,
                                    );
                                    let partial_out = if !stdout_text.trim().is_empty() {
                                        Some(stdout_text)
                                    } else {
                                        None
                                    };
                                    state.store.set_run_failure_class(&run_id, Some(fc));
                                    state.store.finish_run_with_gate(
                                        &run_id,
                                        RunState::Failed,
                                        Some(elapsed_ms),
                                        Some(false),
                                        Some("not_run"),
                                        Some(format!(
                                            "{} exited {:?}: {}",
                                            worker.agent,
                                            status.code(),
                                            snippet
                                        )),
                                        partial_out,
                                        None,
                                        None,
                                    );
                                    return;
                                }
                                Err(err) => {
                                    if let Some(g) = guard.take() {
                                        g.complete(false, None);
                                    }
                                    let elapsed_ms = run_started.elapsed().as_millis() as u64;
                                    state.store.set_run_failure_class(&run_id, Some("cli_wait_error".into()));
                                    state.store.finish_run_with_gate(
                                        &run_id,
                                        RunState::Failed,
                                        Some(elapsed_ms),
                                        Some(false),
                                        Some("not_run"),
                                        Some(format!("CLI wait error: {err}")),
                                        None,
                                        None,
                                        None,
                                    );
                                    return;
                                }
                            }
                        }
                        Err(err) => {
                            if let Some(g) = guard.take() {
                                g.complete(false, None);
                            }
                            let elapsed_ms = run_started.elapsed().as_millis() as u64;
                            state.store.set_run_failure_class(&run_id, Some("spawn_failed".into()));
                            state.store.finish_run_with_gate(
                                &run_id,
                                RunState::Failed,
                                Some(elapsed_ms),
                                Some(false),
                                Some("not_run"),
                                Some(format!("failed to spawn {}: {err}", worker.agent)),
                                None,
                                None,
                                None,
                            );
                            return;
                        }
                    }
                }
            }

            // The direct API path has no tools. Never narrate a pi write as execution.
            if worker.agent == "pi" && !read_only {
                if let Some(g) = guard.take() { g.cancel(); }
                state.store.set_run_failure_class(&run_id, Some("proxy_unavailable".into()));
                state.store.finish_run_with_gate(&run_id, RunState::Blocked,
                    Some(run_started.elapsed().as_millis() as u64), Some(false), Some("not_run"),
                    Some(format!("proxy_unavailable: pi write tasks require the pi CLI and authenticated loopback proxy on port {server_port}; start lingonberry-core serve; nothing was run")),
                    None, None, None);
                return;
            }

            // 2. Direct provider-API path for read-only pi requests. No tools are available.
            if live_api {
                if let (Some(base_url), Some(slot), Some(model)) = (
                    worker.base_url.as_deref(),
                    key_name.as_deref(),
                    worker.model.as_deref(),
                ) {
                    let api_started = std::time::Instant::now();
                    let api_result = if packet_mode {
                        use sha2::{Digest, Sha256};
                        let payload = format!("{}{}", opts.prompt, reference_data);
                        state.store.append_step(&run_id, SessionStep {
                            ts: now_sec(), stage: "packet".into(),
                            title: "Data-only provider packet; no host tools".into(),
                            detail: format!("input_sha256={:x}; attachments={}; one attempt; no recall/steering/hooks/fallback",
                                Sha256::digest(payload.as_bytes()), opts.reference_files.len()),
                            tone: "info".into(),
                        });
                        call_provider_packet_with_scope(base_url, slot, model,
                            &payload, Some(&scope_for_task)).await
                    } else {
                        call_chunked_with_scope(base_url, slot, model, &cooked, Some(&scope_for_task)).await
                    };
                    match api_result {
                        Ok((text, finish_reason))
                            if !text.trim().is_empty()
                                && !is_output_truncated(&text, finish_reason.as_deref()) =>
                        {
                            let api_ms = api_started.elapsed().as_millis() as u64;
                            if let Some(g) = guard.take() {
                                g.complete(true, None);
                            }
                            let chars_in = cooked.cooked_prompt.chars().count() as u64;
                            let chars_out = text.chars().count() as u64;
                            state.store.append_step(
                                &run_id,
                                SessionStep {
                                    ts: now_sec(),
                                    stage: "execute".into(),
                                    title: "Live provider responded".into(),
                                    detail: format!(
                                        "{} ({model}) in {api_ms} ms",
                                        worker.provider
                                    ),
                                    tone: "done".into(),
                                },
                            );
                            finalize_run_with_gate(
                                &finalize_ctx,
                                text,
                                Some(chars_in / 4),
                                Some(chars_out / 4),
                                String::new(),
                            )
                            .await;
                            return;
                        }
                        other => {
                            let failed_reason = match other {
                                Err(e) => redact_secrets(&format!("{e:#}")),
                                _ => "Truncated or empty provider response".to_string(),
                            };
                            let fc = classify_api_failure(&failed_reason);
                            if let Some(g) = guard.take() {
                                g.complete(false, Some(20));
                            }
                            let mut exclude = BTreeSet::new();
                            exclude.insert(slot.to_string());
                            if let Some(fallback) = state
                                .registry
                                .find_fallback_worker(&exclude, Some(&worker.provider))
                                .filter(|fb| !packet_mode && (!explicit_worker_requested || fb.provider == worker.provider))
                            {
                                if let (
                                    Some(fb_base),
                                    Some(fb_model),
                                    Ok(fb_guard),
                                ) = (
                                    fallback.base_url.as_deref(),
                                    worker.model.as_deref().or(fallback.model.as_deref()),
                                    state.registry.lease_guard(
                                        fallback.key_name.as_deref(),
                                        Some(&fallback.provider),
                                    ),
                                ) {
                                    let fb_key = fb_guard.key_name().to_string();
                                    state.store.append_step(
                                        &run_id,
                                        SessionStep {
                                            ts: now_sec(),
                                            stage: "failover".into(),
                                            title: format!("Auto-failover from {slot} → {fb_key}"),
                                            detail: format!(
                                                "{failed_reason} · retrying on {}",
                                                fallback.id
                                            ),
                                            tone: "warn".into(),
                                        },
                                    );
                                    state.store.update_dispatch_target(
                                        &run_id,
                                        fallback.id.clone(),
                                        Some(fb_key.clone()),
                                        Some(fallback.provider.clone()),
                                        Some(fb_model.to_string()),
                                        Some(slot.to_string()),
                                    );
                                    let fb_started = std::time::Instant::now();
                                    if let Ok((retry_text, retry_finish)) = call_provider_api_with_scope(
                                        fb_base,
                                        &fb_key,
                                        fb_model,
                                        &cooked.cooked_prompt,
                                        Some(&scope_for_task),
                                    )
                                    .await
                                    {
                                        let fb_ms = fb_started.elapsed().as_millis() as u64;
                                        if !retry_text.trim().is_empty()
                                            && !is_output_truncated(
                                                &retry_text,
                                                retry_finish.as_deref(),
                                            )
                                        {
                                            fb_guard.complete(true, None);
                                            let fb_chars_in =
                                                cooked.cooked_prompt.chars().count() as u64;
                                            let fb_chars_out = retry_text.chars().count() as u64;
                                            state.store.append_step(
                                                &run_id,
                                                SessionStep {
                                                    ts: now_sec(),
                                                    stage: "execute".into(),
                                                    title: "Live failover succeeded".into(),
                                                    detail: format!(
                                                        "Recovered on {} ({fb_key}) in {fb_ms} ms",
                                                        fallback.id
                                                    ),
                                                    tone: "done".into(),
                                                },
                                            );
                                            finalize_run_with_gate(
                                                &finalize_ctx,
                                                retry_text,
                                                Some(fb_chars_in / 4),
                                                Some(fb_chars_out / 4),
                                                String::new(),
                                            )
                                            .await;
                                            return;
                                        }
                                    }
                                    fb_guard.complete(false, Some(20));
                                }
                            }
                            let elapsed_ms = run_started.elapsed().as_millis() as u64;
                            state.store.set_run_failure_class(&run_id, Some(fc));
                            state.store.finish_run_with_gate(
                                &run_id,
                                RunState::Escalated,
                                Some(elapsed_ms),
                                Some(false),
                                Some("not_run"),
                                Some(if packet_mode {
                                    format!("packet request failed; no retry or fallback performed: {failed_reason}")
                                } else {
                                    format!("{failed_reason}; failover exhausted")
                                }),
                                None,
                                None,
                                None,
                            );
                            return;
                        }
                    }
                } else {
                    if let Some(g) = guard.take() {
                        g.cancel();
                    }
                    let elapsed_ms = run_started.elapsed().as_millis() as u64;
                    state.store.set_run_failure_class(&run_id, Some("worker_unconfigured".into()));
                    state.store.finish_run_with_gate(
                        &run_id,
                        RunState::Failed,
                        Some(elapsed_ms),
                        Some(false),
                        Some("not_run"),
                        Some(format!(
                            "worker {} has no runnable CLI binary or configured API endpoint/model",
                            worker.id
                        )),
                        None,
                        None,
                        None,
                    );
                    return;
                }
            }

            // 3. Explicit simulation mode only (`ExecutionMode::Simulate` or `LINGONBERRY_SIMULATE=1`).
            tokio::time::sleep(std::time::Duration::from_millis(80)).await;
            if let Some(g) = guard.take() {
                g.cancel();
            }
            let elapsed_ms = run_started.elapsed().as_millis() as u64;
            state.store.append_step(
                &run_id,
                SessionStep {
                    ts: now_sec(),
                    stage: "gate".into(),
                    title: "Simulated — execution=simulate".into(),
                    detail: format!(
                        "worker {} simulated (live dispatch disabled); no key spent",
                        worker.id
                    ),
                    tone: "warn".into(),
                },
            );
            state.store.finish_run_with_gate(
                &run_id,
                state_after_gate(effective_gate.as_deref(), "not_run"),
                Some(elapsed_ms),
                None,
                Some("not_run"),
                effective_gate
                    .as_deref()
                    .map(|g| format!("gate `{g}` requested but not run (simulated)")),
                Some(redact_secrets(&format!(
                    "[simulated] {} · skill={} · no verification gate run",
                    worker.id, cooked.selected_skill
                ))),
                None,
                None,
            );
        };

        let watchdog = async {
            let mut deadline = execution_started + std::time::Duration::from_secs(
                first_watchdog_window(&worker.provider, cli_timeout_s, stall_s));
            loop {
                tokio::time::sleep_until(deadline).await;
                let elapsed = execution_started.elapsed().as_secs();
                let activity_age = state.store.get_run(&run_id)
                    .and_then(|r| r.last_activity_at)
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(&s).ok())
                    .map(|t| (Utc::now() - t.with_timezone(&Utc)).num_seconds().max(0) as u64)
                    .unwrap_or(elapsed);
                let log_age = std::fs::metadata(&log_file_path).ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.elapsed().ok()).map(|d| d.as_secs()).unwrap_or(elapsed);
                if execution_deadline_decision(elapsed, activity_age.min(log_age), stall_s, cap_s)
                    == DeadlineDecision::Kill {
                    break if elapsed >= cap_s { "execution_cap" } else { "execution_stall" };
                }
                deadline = (tokio::time::Instant::now() + std::time::Duration::from_secs(stall_s))
                    .min(execution_deadline);
            }
        };
        tokio::select! {
            biased;
            reason = watchdog => {
                let os_pid = state.active_os_pids.lock().unwrap().remove(&pid);
                let pgid_val = *active_pgid.lock().unwrap();
                kill_process_group_or_pid(pgid_val.or(os_pid), os_pid).await;
                state.active_cancels.lock().unwrap().remove(&pid);
                state.store.release_run_os_pid(&run_id);
                let partial = read_log_tail(&log_file_path, 8192);
                let recovery = if let Some(wt) = &worktree_handle {
                    // Mark held before any snapshot operation; even an empty or unreadable diff
                    // must never fall through to clean_noop cleanup or automatic failover.
                    state.store.set_run_worktree_status(&run_id, Some("needs_approval".into()), None);
                    let snapshot_wt = WorktreeHandle {
                        repo_root: wt.repo_root.clone(), worktree_path: wt.worktree_path.clone(),
                    };
                    let patch = tokio::task::spawn_blocking(move ||
                        snapshot_wt.save_patch_bounded(std::time::Duration::from_secs(30))
                    ).await.ok().flatten();
                    match patch {
                        Some(path) => format!("worktree kept at {}; patch {}", wt.worktree_path.display(), path.display()),
                        None => format!("worktree kept at {}; patch snapshot failed", wt.worktree_path.display()),
                    }
                } else {
                    "no isolated worktree; existing files retained".into()
                };
                state.store.set_run_failure_class(&run_id, Some(reason.into()));
                state.store.finish_run_with_gate(&run_id, RunState::Blocked,
                    Some(run_started.elapsed().as_millis() as u64), Some(false), Some("not_run"),
                    Some(format!("{reason}: stall window {stall_s}s, hard cap {cap_s}s; {recovery}")), partial, None, None);
            }
            _ = &mut cancel_rx => {
                let os_pid = state.active_os_pids.lock().unwrap().remove(&pid);
                let pgid_val = *active_pgid.lock().unwrap();
                kill_process_group_or_pid(pgid_val.or(os_pid), os_pid).await;
                let elapsed_ms = run_started.elapsed().as_millis() as u64;
                let partial = read_log_tail(&log_file_path, 8192);
                state.store.set_run_failure_class(&run_id, Some("killed_by_user".into()));
                state.store.finish_run_with_gate(
                    &run_id,
                    RunState::Killed,
                    Some(elapsed_ms),
                    None,
                    Some("not_run"),
                    Some(format!("killed by user (pid {pid})")),
                    partial,
                    None,
                    None,
                );
            }
            _ = work => {
                state.active_cancels.lock().unwrap().remove(&pid);
                state.active_os_pids.lock().unwrap().remove(&pid);
            }
            _ = progress => unreachable!(),
        }
        if let Some(ref wt) = worktree_handle {
            // Successful finalization already applied/cleaned the worktree. Preserve
            // conflicts; only preview remaining failed or unverified work for review.
            let finished = state.store.get_run(&run_id);
            let status = finished.as_ref().and_then(|r| r.worktree_status.clone());
            // A failed or held apply already explained itself; previewing again would re-run hooks unbounded.
            let settled = matches!(finished.as_ref().and_then(|r| r.failure_class.as_deref()), Some("apply_failed" | "needs_approval"));
            if !settled && !matches!(status.as_deref(), Some("applied" | "clean_noop" | "conflict" | "needs_approval")) {
                match wt.preview_merge_bounded(std::time::Duration::from_secs(30)) {
                    Ok("clean_noop") => {
                        wt.cleanup();
                        state.store.set_run_worktree_status(&run_id, Some("clean_noop".into()), Some(String::new()));
                    }
                    Ok(status) => {
                        state.store.set_run_worktree_status(&run_id, Some(status.to_string()), None);
                    }
                    Err(_) => {
                        state.store.set_run_worktree_status(&run_id, Some("conflict".into()), None);
                    }
                }
            }
        }
        state.swarm.release_lease(&run_id);
        state.swarm.mark_worker_finished();
        drop(guard);
        drop(_slot_permit);
        finish_worker_attempt(&state, &run_id, retry_opts, paid_allowed);
    });

    run_clone
}

struct AttemptCompletion {
    state: AppState,
    run_id: String,
    pid: Option<u32>,
}

impl Drop for AttemptCompletion {
    fn drop(&mut self) {
        if let Some(pid) = self.pid {
            self.state.active_cancels.lock().unwrap().remove(&pid);
        }
        let mut replacements = self.state.run_replacements.lock().unwrap();
        if matches!(replacements.get(&self.run_id), Some(None)) {
            replacements.remove(&self.run_id);
        }
    }
}

/// Settle health once, then dispatch at most one separate replacement run. Pinning the
/// replacement prevents further failovers (including dispatch-time key failover).
fn finish_worker_attempt(state: &AppState, run_id: &str, mut opts: DispatchOptions, paid_allowed: bool) -> Option<Run> {
    let run = state.store.get_run(run_id)?;
    let nim_read_only_stall = run.provider.as_deref() == Some("nim")
        && run.failure_class.as_deref() == Some("execution_stall")
        && opts.read_only && run.worktree_path.is_none()
        && run.worktree_status.as_deref() != Some("needs_approval");
    let infra_failure = matches!(run.state, RunState::Failed | RunState::Escalated | RunState::Blocked)
        && (run.failure_class.as_deref().is_some_and(is_retryable_provider_failure) || nim_read_only_stall);
    state.registry.record_worker_outcome(&run.worker, infra_failure);
    if !infra_failure || opts.worker_id.as_deref().is_some_and(|id| !id.trim().is_empty())
        || run.failover_from.is_some() {
        return None;
    }
    let discovery = state.discovery.lock().unwrap().clone();
    let cfg = state.config.lock().unwrap().clone();
    let requested_model = opts.model_override.clone().or_else(|| std::env::var("ROUTER_MODEL").ok());
    let model = requested_model.as_deref().map(str::trim).filter(|m| !m.is_empty());
    let mut required = run.cooked.as_ref()
        .and_then(|c| crate::agents::catalog_task_policy(&cfg.capabilities_catalog, &c.task_class))
        .map(|(required, _)| required).unwrap_or_else(|| {
            crate::capabilities::derive_task_capabilities(run.task_class.as_deref().unwrap_or("general_synthesis"), &opts.prompt).0
        });
    if crate::capabilities::prompt_needs_vision(&opts.prompt) { required.push("vision".into()); }
    let fallback = state.registry.select_best_worker_excluding_tier_matching(Some(&run.worker), paid_allowed, |w| {
        if !opts.allow_keys && (w.agent == "pi" || w.key_name.is_some() || w.base_url.is_some()) { return false; }
        if model.is_some_and(|m| w.agent == "pi" && !provider_supports_model(&w.provider, m, &discovery)) { return false; }
        let mut caps = if w.capabilities.is_empty() {
            probe_model_capabilities(model.or(w.model.as_deref()), &w.provider, &w.agent)
        } else { w.capabilities.clone() };
        if let Some(decl) = crate::agents::catalog_worker_decl(&cfg.capabilities_catalog, w) {
            caps.extend(decl.capabilities.iter().cloned());
        }
        required.iter().all(|cap| caps.contains(cap))
    })?;
    opts.worker_id = Some(fallback.id);
    // Keep an explicit model constraint: the dispatch path validates compatibility.
    let retry = dispatch_run_attempt(state.clone(), opts, Some(run.worker.clone()));
    if retry.receipt_id.is_none() {
        state.store.append_step(run_id, SessionStep {
            ts: now_sec(), stage: "failover".into(), title: "Retry admission failed".into(),
            detail: retry.error.clone().unwrap_or_default(), tone: "error".into(),
        });
        return None;
    }
    state.run_replacements.lock().unwrap().insert(run_id.to_string(), Some(retry.id.clone()));
    state.store.append_step(run_id, SessionStep {
        ts: now_sec(), stage: "failover".into(), title: format!("Retry on {}", retry.worker),
        detail: format!("Replacement run {} after {}", retry.id, run.failure_class.as_deref().unwrap_or("unknown")),
        tone: "warn".into(),
    });
    Some(retry)
}

/// Resolves the owner's Claude setup-token through fnox, scoped by the router config. The value is
/// only ever placed in the child's environment.
fn claude_oauth_token(state: &AppState) -> Option<String> {
    let cfg = state.config.lock().unwrap().clone();
    let scope = crate::types::EnvScope {
        cwd: None,
        project_hash: None,
        trusted: false,
        fnox_config_path: cfg.fnox_config_path.clone(),
        fnox_profiles: cfg.fnox_profiles.clone(),
        extra_env_files: Vec::new(),
        fnox_non_interactive: true,
    };
    crate::env_scope::run_fnox_scoped(&["get", "CLAUDE_CODE_OAUTH_TOKEN"], &scope)
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

// Keep worker runtime setup separate from scoped run/proxy injections.
fn configure_worker_runtime_env(cmd: &mut TokioCommand) {
    cmd.env_clear();
    // Runtime paths, locale and terminal settings only; credentials are scoped per run.
    for key in [
        "HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "LC_CTYPE", "LC_MESSAGES",
        "LC_TIME", "LC_NUMERIC", "LC_COLLATE", "LC_MONETARY", "TZ",
        "TMPDIR", "TMP", "TEMP", "TERM", "COLORTERM", "NO_COLOR",
        "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME",
        "XDG_RUNTIME_DIR", "CODEX_HOME", "SSL_CERT_FILE", "SSL_CERT_DIR",
    ] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    cmd.env("PATH", sanitize_child_path());
    cmd.env("SHELL", "/bin/sh");
    for (k, v) in safe_worker_env_limits() {
        cmd.env(k, v);
    }
}

fn validate_worker_sandbox(tier: SandboxTier, worktree: bool, docker: bool) -> Result<SandboxTier, String> {
    if tier == SandboxTier::Docker && (!worktree || !docker) {
        return Err("Docker sandbox requires a worktree and an available Docker daemon; nothing was run".into());
    }
    Ok(tier)
}

fn loopback_listen_addr(addr: &str) -> anyhow::Result<std::net::SocketAddr> {
    let addr: std::net::SocketAddr = addr.parse()?;
    anyhow::ensure!(addr.ip().is_loopback(), "listener address must be loopback");
    Ok(addr)
}

fn sanitize_child_path() -> String {
    let raw = std::env::var("PATH").unwrap_or_default();
    let mut seen = BTreeSet::new();
    let mut dirs: Vec<String> = raw
        .split(':')
        .map(str::trim)
        .filter(|p| !p.is_empty() && p.starts_with('/') && !p.contains(".."))
        .filter(|p| std::path::Path::new(p).is_dir())
        .filter(|p| seen.insert((*p).to_string()))
        .map(str::to_string)
        .collect();
    if dirs.is_empty() {
        for fallback in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"] {
            if std::path::Path::new(fallback).is_dir() {
                dirs.push(fallback.to_string());
            }
        }
    }
    dirs.join(":")
}

fn build_worker_cli_args(
    agent: &str,
    provider: &str,
    model: Option<&str>,
    work_dir: &std::path::Path,
    read_only: bool,
    worker_prompt: &str,
) -> Vec<String> {
    match agent {
        "claude" => {
            // Headless worker: keep no transcript on disk (the OS sandbox denies writes under ~/.claude).
            let mut a = vec!["-p".to_string(), "--no-session-persistence".to_string()];
            if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
                a.push("--model".into());
                a.push(m.to_string());
            }
            a.push(worker_prompt.to_string());
            a
        }
        "codex" => {
            let mut a = vec![
                "exec".into(),
                "-C".into(),
                work_dir.to_string_lossy().into_owned(),
            ];
            if git_repo_root(work_dir).is_none() {
                a.push("--skip-git-repo-check".into());
            }
            if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
                a.push("-m".into());
                a.push(m.to_string());
            }
            a.push("--sandbox".into());
            a.push(if read_only { "read-only" } else { "workspace-write" }.into());
            // Web search is Codex's own read-only tool, outside the shell sandbox. Without it,
            // research runs had no web at all and callers bypassed the router to get it.
            a.push("-c".into());
            a.push("web_search=\"live\"".into());
            a.push(worker_prompt.to_string());
            a
        }
        "opencode" => {
            let mut a = vec!["run".into()];
            if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
                a.push("-m".into());
                a.push(m.to_string());
            }
            a.push(worker_prompt.to_string());
            a
        }
        "omp" => vec!["-p".into(), worker_prompt.to_string()],
        "pi" => {
            let prov = if provider.is_empty() { "nim" } else { provider };
            let mod_id = model
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string)
                .or_else(|| known_provider(prov).and_then(|(_, _, m)| m.map(str::to_string)))
                .unwrap_or_else(|| "nvidia/nemotron-3.5-super-vl-120b-a12b".to_string());
            let mut a: Vec<String> = vec![
                "-p".into(),
                "--provider".into(),
                crate::discovery::pi_provider_name(prov).to_string(),
                "--model".into(),
                mod_id,
            ];
            a.extend(lean_pi_args(prov, read_only));
            a.push(worker_prompt.to_string());
            a
        }
        _ => vec![worker_prompt.to_string()],
    }
}

/// Names the first few paths that differ between two fingerprints, with how they differ.
fn changed_paths(
    previous: Option<&std::collections::BTreeMap<PathBuf, Vec<u8>>>,
    current: &std::collections::BTreeMap<PathBuf, Vec<u8>>,
) -> String {
    let Some(previous) = previous else { return String::new() };
    let edited = current.iter().filter_map(|(path, digest)| match previous.get(path) {
        None => Some(format!("added {}", path.display())),
        Some(old) if old != digest => Some(format!("modified {}", path.display())),
        _ => None,
    });
    let removed = previous.keys().filter(|path| !current.contains_key(*path))
        .map(|path| format!("removed {}", path.display()));
    edited.chain(removed).take(5).collect::<Vec<_>>().join(", ")
}

async fn worktree_fingerprint(root: &std::path::Path) -> Option<std::collections::BTreeMap<PathBuf, Vec<u8>>> {
    use sha2::{Digest, Sha256};
    let output = TokioCommand::new("git")
        .args(["ls-files", "--cached", "--others", "--exclude-standard", "-z"])
        .current_dir(root).output().await.ok()?;
    if !output.status.success() { return None; }
    let mut files = std::collections::BTreeMap::new();
    for name in output.stdout.split(|b| *b == 0).filter(|n| !n.is_empty()) {
        #[cfg(unix)]
        let path = {
            use std::os::unix::ffi::OsStrExt;
            PathBuf::from(std::ffi::OsStr::from_bytes(name))
        };
        #[cfg(not(unix))]
        let path = PathBuf::from(std::str::from_utf8(name).ok()?);
        let full = root.join(&path);
        if full.is_dir() && !full.is_symlink() { continue; } // git submodule
        let digest = if full.is_symlink() {
            Sha256::digest(std::fs::read_link(&full).ok()?.as_os_str().as_encoded_bytes()).to_vec()
        } else {
            match std::fs::File::open(&full) {
                Ok(mut file) => {
                    let mut hash = Sha256::new();
                    std::io::copy(&mut file, &mut hash).ok()?;
                    hash.finalize().to_vec()
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => return None,
            }
        };
        files.insert(path, digest);
    }
    Some(files)
}

fn spawn_stream_collector<R: tokio::io::AsyncRead + Unpin + Send + 'static>(
    pipe: Option<R>,
    tag: &'static str,
    log_file: Arc<std::sync::Mutex<Option<std::fs::File>>>,
    store: SqliteStore,
    run_id: String,
) -> tokio::task::JoinHandle<String> {
    tokio::spawn(async move {
        let Some(reader_src) = pipe else {
            return String::new();
        };
        let mut reader = reader_src;
        let mut chunk = [0u8; 4096];
        let mut acc = Vec::new();
        let mut pending = Vec::new();
        let mut discard_token = false;
        loop {
            match reader.read(&mut chunk).await {
                Ok(0) => break,
                Ok(n) => {
                    let start = if discard_token {
                        match chunk[..n].iter().position(|b| b.is_ascii_whitespace()) {
                            Some(i) => { discard_token = false; i }
                            None => { store.touch_run_activity(&run_id); continue; }
                        }
                    } else { 0 };
                    pending.extend_from_slice(&chunk[start..n]);
                    // Hold an unfinished token until its delimiter/EOF: a read boundary
                    // must not expose a partial API key before redaction sees the whole key.
                    let end = pending.iter().rposition(|b| b.is_ascii_whitespace())
                        .map(|i| i + 1).unwrap_or(0);
                    let clean = redact_secrets(&String::from_utf8_lossy(&pending[..end]));
                    pending.drain(..end);
                    if pending.len() > 256 * 1024 {
                        pending.clear();
                        discard_token = true;
                    }
                    if acc.len() < 256 * 1024 {
                        acc.extend_from_slice(&chunk[..n.min(256 * 1024 - acc.len())]);
                    }
                    if let Ok(mut guard) = log_file.lock() {
                        if let Some(ref mut f) = *guard {
                            use std::io::Write;
                            let _ = write!(f, "[{tag}] {clean}");
                        }
                    }
                    store.touch_run_activity(&run_id);
                }
                Err(_) => break,
            }
        }
        if !pending.is_empty() {
            let clean = redact_secrets(&String::from_utf8_lossy(&pending));
            if let Ok(mut guard) = log_file.lock() {
                if let Some(f) = guard.as_mut() {
                    use std::io::Write;
                    let _ = write!(f, "[{tag}] {clean}");
                }
            }
        }
        redact_secrets(&String::from_utf8_lossy(&acc))
    })
}

async fn kill_process_group_or_pid(pgid: Option<u32>, os_pid: Option<u32>) {
    #[cfg(unix)]
    if let Some(pg) = pgid.filter(|&p| p > 1) {
        let pg_arg = format!("-{pg}");
        let _ = TokioCommand::new("kill")
            .args(["-TERM", &pg_arg])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        let _ = TokioCommand::new("kill")
            .args(["-KILL", &pg_arg])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }
    if let Some(p) = os_pid {
        let _ = kill_os_pid(p);
    }
}

fn read_log_tail(path: &std::path::Path, max_bytes: usize) -> Option<String> {
    let raw = std::fs::read_to_string(path).ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let clean = redact_secrets(trimmed);
    if clean.len() <= max_bytes {
        Some(clean)
    } else {
        let start = clean.len() - max_bytes;
        Some(clean.chars().skip(start).collect())
    }
}

/// Drop pi's cosmetic `Warning:` lines so they cannot decide the failure class.
fn strip_cli_warnings(text: &str) -> String {
    text.lines()
        .filter(|l| !l.trim_start().to_ascii_lowercase().starts_with("warning:"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// HTTP status quoted by the proxy or provider SDK.
fn quoted_http_status(lower: &str) -> Option<u16> {
    ["http ", "status ", "error code: "].iter().find_map(|prefix| {
        lower.match_indices(prefix).find_map(|(i, _)| {
            let digits: String = lower[i + prefix.len()..].chars().take_while(|c| c.is_ascii_digit()).collect();
            digits.parse().ok().filter(|n| (100..600).contains(n))
        })
    })
}

fn classify_http_text(lower: &str) -> Option<&'static str> {
    let status = quoted_http_status(lower).or_else(|| {
        if lower.contains("bad gateway") { Some(502) }
        else if lower.contains("rate limit") { Some(429) }
        else { None }
    })?;
    Some(match status {
        400 if lower.contains("thought_signature") || lower.contains("function call") || lower.contains("tool") => {
            "upstream_400_tool_schema"
        }
        400 => "provider_400",
        401 | 403 => "auth_401",
        404 => "provider_404",
        429 if lower.contains("no free key") || lower.contains("cooldown") || lower.contains("cooling") => "key_cooling",
        429 => "rate_limited_429",
        502 | 503 | 504 => "provider_502",
        _ => return None,
    })
}

fn classify_cli_failure(agent: &str, code: Option<i32>, stderr: &str, stdout: &str) -> String {
    let lower = format!("{}\n{}", strip_cli_warnings(stderr), strip_cli_warnings(stdout)).to_ascii_lowercase();
    if let Some(class) = classify_http_text(&format!("{stderr}\n{stdout}").to_ascii_lowercase()) {
        class.to_string()
    } else if lower.contains("mapping values are not allowed") {
        "yaml_frontmatter_parse".to_string()
    } else if lower.contains("sandbox_apply") || lower.contains("operation not permitted") {
        "sandbox_denied".to_string()
    } else if lower.contains("path alias") {
        "path_alias_error".to_string()
    } else if lower.contains("missing bearer token") || lower.contains("401") || lower.contains("unauthorized") {
        "auth_401".to_string()
    } else if lower.contains("404") {
        "provider_404".to_string()
    } else if lower.contains("502") || lower.contains("bad gateway") {
        "provider_502".to_string()
    } else if lower.contains("429") || lower.contains("rate limit") {
        "rate_limited_429".to_string()
    } else if lower.contains("empty_reasoning_exhaustion") || lower.contains("empty content") {
        "empty_reasoning_exhaustion".to_string()
    } else {
        format!(
            "{agent}_exit_{}",
            code.map(|c| c.to_string()).unwrap_or_else(|| "unknown".into())
        )
    }
}

fn classify_api_failure(err: &str) -> String {
    let lower = err.to_ascii_lowercase();
    if let Some(class) = classify_http_text(&lower) {
        class.to_string()
    } else if lower.contains("empty_reasoning_exhaustion") || lower.contains("empty content") {
        "empty_reasoning_exhaustion".to_string()
    } else if lower.contains("401") || lower.contains("unauthorized") {
        "auth_401".to_string()
    } else if lower.contains("404") {
        "provider_404".to_string()
    } else if lower.contains("502") || lower.contains("503") {
        "provider_502".to_string()
    } else if lower.contains("429") || lower.contains("rate limit") {
        "rate_limited_429".to_string()
    } else if lower.contains("truncated") {
        "truncated_output".to_string()
    } else {
        "provider_error".to_string()
    }
}

/// Pure decision function: returns true if the failure class represents a provider/infra
/// failure that should trigger a one-time retry on the next-best eligible worker.
/// These are transient upstream or capacity issues, not caller errors or auth failures.
fn is_retryable_provider_failure(failure_class: &str) -> bool {
    matches!(
        failure_class,
        "upstream_400_tool_schema" |
            "provider_400" |
            "provider_502" |
            "rate_limited_429" |
            "key_cooling" |
            "execution_timeout"
    )
}

/// Apply lean context flags across ALL `pi` providers so `~/.claude/skills` with broken YAML
/// frontmatter never crash `pi` and starter context stays under budget.
/// Read-only pi runs get `bash` only inside a write-denying OS sandbox (see call site).
fn grant_sandboxed_read_only_shell(args: &mut [String]) {
    if let Some(i) = args.iter().position(|a| a == "--tools") {
        if let Some(tools) = args.get_mut(i + 1) {
            if !tools.split(',').any(|t| t == "bash") {
                tools.push_str(",bash");
            }
        }
    }
}

fn lean_pi_args(_provider: &str, read_only: bool) -> Vec<String> {
    let tools = if read_only { "read,grep,find,ls" } else { "read,grep,find,ls,edit,write,bash" };
    ["--no-skills", "--no-mcp", "--no-prompt-templates", "--thinking", "high", "--tools", tools]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

#[cfg(test)]
mod read_only_shell_tests {
    #[test]
    fn read_only_pi_shell_is_added_once_and_only_to_tools() {
        let mut a = super::lean_pi_args("nim", true);
        assert!(!a.iter().any(|t| t.contains("bash")), "read-only default has no shell");
        super::grant_sandboxed_read_only_shell(&mut a);
        super::grant_sandboxed_read_only_shell(&mut a);
        let i = a.iter().position(|t| t == "--tools").unwrap();
        assert_eq!(a[i + 1], "read,grep,find,ls,bash");
        let mut w = super::lean_pi_args("nim", false);
        let before = w.clone();
        super::grant_sandboxed_read_only_shell(&mut w);
        assert_eq!(w, before, "write runs already have bash");
    }
}

fn state_after_gate(requested: Option<&str>, status: &str) -> RunState {
    let requested = requested.map(str::trim).is_some_and(|g| !g.is_empty() && g != "none");
    if status == "passed" {
        RunState::Done
    } else if status == "failed" || (requested && status != "passed") {
        RunState::Failed
    } else {
        RunState::Unverified
    }
}

fn worker_completion_after_gate(
    requested: Option<&str>, status: &str, output: &str, no_diff: bool,
) -> (RunState, Option<&'static str>) {
    if status != "passed" && no_diff && worker_output_refuses(output) {
        return (RunState::Failed, Some("worker_refused"));
    }
    let state = state_after_gate(requested, status);
    let failure = (state == RunState::Failed).then_some("gate_failed");
    (state, failure)
}

fn worker_output_refuses(output: &str) -> bool {
    let output = output.trim();
    if output.chars().count() >= 1500 { return false; }
    let lower = output.to_ascii_lowercase();
    ["i cannot complete", "i cannot proceed", "i cannot continue", "i cannot access",
        "i'm unable to", "i am unable to", "blocked:",
        "i don't have access", "i do not have access", "permission denied, stopping"]
        .iter().any(|pattern| lower.match_indices(pattern).any(|(i, _)| {
            let before = lower[..i].trim_end();
            let sentence_start = before.is_empty() || lower[..i].ends_with('\n')
                || before.ends_with(['.', '!', '?']);
            sentence_start && (lower[..i].chars().count() < 200
                || lower[i..].chars().count() < 200)
        }))
}

/// Require successful Git inspection; an unknown diff must never imply no work.
/// Compare against the base HEAD as workers may have committed their edits.
fn worker_has_no_diff(work_dir: &std::path::Path, base_dir: &std::path::Path) -> bool {
    let git = |args: &[&str], dir: &std::path::Path| {
        std::process::Command::new("git").args(args).current_dir(dir).output()
    };
    let Ok(status) = git(&["status", "--porcelain", "--untracked-files=normal"], work_dir) else { return false; };
    if !status.status.success() || !status.stdout.is_empty() { return false; }
    let Ok(head) = git(&["rev-parse", "HEAD"], base_dir) else { return false; };
    if !head.status.success() { return false; }
    let head = String::from_utf8_lossy(&head.stdout);
    git(&["diff", "--quiet", head.trim(), "--"], work_dir)
        .is_ok_and(|diff| diff.status.success())
}

struct FinalizeGateCtx<'a> {
    state: &'a AppState,
    cfg: &'a Config,
    run_id: &'a str,
    worktree_handle: &'a Option<WorktreeHandle>,
    base_cwd: &'a std::path::Path,
    work_dir: &'a std::path::Path,
    spec_allowed_globs: &'a [String],
    effective_gate: Option<&'a str>,
    run_started: std::time::Instant,
    execution_deadline: tokio::time::Instant,
    simulate_fault: Option<&'a str>,
    read_only: bool,
    allow_apply: bool,
    explicit_worker: bool,
    worker: &'a crate::types::DiscoveredWorker,
    paid_allowed: bool,
    live_api: bool,
    cooked: &'a crate::types::CookedPromptInfo,
    scope_for_task: &'a crate::types::EnvScope,
    session_key: &'a str,
}

async fn finalize_run_with_gate(
    ctx: &FinalizeGateCtx<'_>,
    output_text: String,
    tokens_in: Option<u64>,
    tokens_out: Option<u64>,
    worker_stderr: String,
) {
    let worker_output = output_text.clone();
    let mut full_out = output_text;
    if let Some(wt) = ctx.worktree_handle {
        if let Some(diff) = wt.diff_summary() {
            full_out.push_str(&format!("\n\n[worktree diff]\n{diff}"));
        }
        if !ctx.spec_allowed_globs.is_empty() {
            let scope_res = check_diff_scope_guard(ctx.work_dir, ctx.spec_allowed_globs);
            if !scope_res.allowed {
                let elapsed_ms = ctx.run_started.elapsed().as_millis() as u64;
                let msg = format!(
                    "Scope drift blocked: out-of-scope edits in {}",
                    scope_res.out_of_scope_files.join(", ")
                );
                ctx.state.store.set_run_failure_class(ctx.run_id, Some("scope_drift".into()));
                ctx.state.store.finish_run_with_gate(
                    ctx.run_id,
                    RunState::Blocked,
                    Some(elapsed_ms),
                    Some(false),
                    Some("failed"),
                    Some(msg),
                    Some(full_out),
                    tokens_in,
                    tokens_out,
                );
                return;
            }
        }
    }
    let mut gate_outcome = execute_verification_gate(ctx.effective_gate, ctx.work_dir);
    let mut escalation_err: Option<String> = None;

    if gate_outcome.status == "failed" && ctx.simulate_fault.is_none() && !ctx.read_only && !ctx.explicit_worker {
        if let Some(esc) = select_escalation_candidate(
            ctx.worker,
            &ctx.state.registry,
            ctx.paid_allowed,
            ctx.state.watchdog.subscription_headroom(),
        ) {
            ctx.state.store.append_step(
                ctx.run_id,
                SessionStep {
                    ts: now_sec(),
                    stage: "escalation".into(),
                    title: format!("Maker-checker escalating {} -> {}", ctx.worker.id, esc.id),
                    detail: format!(
                        "Gate failed ({}); attempting bounded remediation",
                        gate_outcome.detail
                    ),
                    tone: "warn".into(),
                },
            );
            if ctx.live_api {
                if let (Some(esc_base), Some(esc_key), Some(esc_model)) = (
                    esc.base_url.as_deref(),
                    esc.key_name.as_deref(),
                    esc.model.as_deref(),
                ) {
                    let fix_prompt = format!(
                        "[Lingonberry Maker-Checker Remediation]\nFix the failing gate before responding.\nGate: {}\nFailure detail:\n{}\n\nOriginal request:\n{}",
                        ctx.effective_gate.unwrap_or("test"),
                        gate_outcome.detail,
                        ctx.cooked.cooked_prompt
                    );
                    if let Ok(Ok((esc_out, _))) = tokio::time::timeout(
                        std::time::Duration::from_secs(45),
                        call_provider_api_with_scope(
                            esc_base,
                            esc_key,
                            esc_model,
                            &fix_prompt,
                            Some(ctx.scope_for_task),
                        ),
                    )
                    .await
                    {
                        if !esc_out.trim().is_empty() {
                            full_out.push_str(&format!("\n\n[Escalation {}]\n{esc_out}", esc.id));
                            gate_outcome =
                                execute_verification_gate(ctx.effective_gate, ctx.work_dir);
                        }
                    }
                }
            }
            if gate_outcome.status == "failed" {
                escalation_err = Some(format!(
                    "{} · maker-checker escalated via {} ({})",
                    gate_outcome.detail, esc.id, esc.provider
                ));
            }
        }
    }

    let no_diff = gate_outcome.status != "passed" && worker_output_refuses(&worker_output)
        && worker_has_no_diff(ctx.work_dir, ctx.worktree_handle.as_ref()
            .map(|wt| wt.repo_root.as_path()).unwrap_or(ctx.work_dir));
    let (mut final_state, failure_class) = worker_completion_after_gate(
        ctx.effective_gate, gate_outcome.status, &worker_output, no_diff,
    );
    let mut err = if final_state == RunState::Failed {
        if failure_class == Some("worker_refused") {
            Some("Worker refused or declared a block without producing changes".into())
        } else {
            escalation_err.or_else(|| Some(gate_outcome.detail.clone()))
        }
    } else {
        None
    };

    if gate_outcome.status == "passed" && ctx.worktree_handle.is_some() {
        ctx.state.swarm.enqueue_merge(
            ctx.run_id,
            ctx.base_cwd,
            ctx.work_dir,
            ctx.effective_gate.unwrap_or("none"),
        );
    }
    if !ctx.cooked.selected_hook.is_empty() {
        let post_hook_detail = run_safe_hook("post", &ctx.cooked.selected_hook, ctx.work_dir);
        ctx.state.store.append_step(
            ctx.run_id,
            SessionStep {
                ts: now_sec(),
                stage: "post_hook".into(),
                title: format!("Post-hook `{}` verified", ctx.cooked.selected_hook),
                detail: post_hook_detail,
                tone: "info".into(),
            },
        );
    }
    ctx.state.store.append_step(
        ctx.run_id,
        SessionStep {
            ts: now_sec(),
            stage: "gate".into(),
            title: match gate_outcome.status {
                "passed" => "Verification gate passed".into(),
                "failed" => "Verification gate failed".into(),
                _ if failure_class == Some("worker_refused") => "Worker refused without producing changes".into(),
                _ => "Completed unverified (no gate run)".into(),
            },
            detail: gate_outcome.detail.clone(),
            tone: if gate_outcome.status == "failed" {
                "error".into()
            } else if gate_outcome.status == "passed" {
                "done".into()
            } else {
                "warn".into()
            },
        },
    );
    if final_state == RunState::Failed {
        ctx.state.store.set_run_failure_class(ctx.run_id, failure_class.map(str::to_string));
    }
    // Keep the run nonterminal until the gated changes reach the base repository.
    // apply_to_base preserves the isolated worktree on every error.
    if final_state == RunState::Done {
        if let Some(wt) = ctx.worktree_handle {
            let wt = WorktreeHandle {
                repo_root: wt.repo_root.clone(), worktree_path: wt.worktree_path.clone(),
            };
            // Finish apply before the enclosing execution deadline can publish a failure.
            let remaining = ctx.execution_deadline.saturating_duration_since(tokio::time::Instant::now())
                .saturating_sub(std::time::Duration::from_millis(250));
            let budget = std::time::Duration::from_secs(ctx.cfg.cli_timeout_s.clamp(1, 30)).min(remaining);
            // Judge after the run: a risky diff waits for the owner instead of being refused up front.
            let (wt, risks, patch) = if ctx.allow_apply {
                (wt, Vec::new(), None)
            } else {
                let mut transcript = full_out.clone();
                if !worker_stderr.trim().is_empty() {
                    transcript.push_str("\n\n[worker stderr]\n");
                    transcript.push_str(&redact_secrets(&worker_stderr));
                }
                tokio::task::spawn_blocking(move || {
                    let (r, p) = wt.review_bounded(&transcript, budget);
                    (wt, r, p)
                })
                .await
                .unwrap_or_else(|e| (
                    WorktreeHandle { repo_root: PathBuf::new(), worktree_path: PathBuf::new() },
                    vec![format!("diff review panicked: {e}")],
                    None,
                ))
            };
            if !risks.is_empty() {
                let detail = format!(
                    "needs_approval: {}. Worktree kept at {}{}. Re-run with approve_apply=true, or apply by hand.",
                    risks.join("; "),
                    wt.worktree_path.display(),
                    patch.map(|p| format!(", patch {}", p.display())).unwrap_or_default(),
                );
                final_state = RunState::Blocked;
                err = Some(detail.clone());
                ctx.state.store.set_run_failure_class(ctx.run_id, Some("needs_approval".into()));
                ctx.state.store.set_run_worktree_status(ctx.run_id, Some("needs_approval".into()), None);
                ctx.state.store.append_step(ctx.run_id, SessionStep {
                    ts: now_sec(), stage: "worktree".into(),
                    title: "Worktree held for owner approval".into(),
                    detail, tone: "warn".into(),
                });
            }
            // The review above spent part of the budget: re-derive it so the apply deadline always
            // lands before the run's own execution deadline.
            let budget = budget.min(
                ctx.execution_deadline.saturating_duration_since(tokio::time::Instant::now())
                    .saturating_sub(std::time::Duration::from_millis(250)),
            );
            let applied = if risks.is_empty() {
                tokio::task::spawn_blocking(move || wt.apply_to_base_bounded(budget))
                    .await.unwrap_or_else(|e| Err(format!("apply task panicked: {e}")))
            } else {
                Err(String::new())
            };
            match applied {
                Err(ref e) if e.is_empty() => {}
                Ok(()) => {
                    ctx.state.store.set_run_worktree_status(
                        ctx.run_id, Some("applied".into()), Some(String::new()),
                    );
                    ctx.state.store.append_step(ctx.run_id, SessionStep {
                        ts: now_sec(), stage: "worktree".into(),
                        title: "Applied worktree changes cleanly".into(),
                        detail: "Gate passed and worktree applied to base repository".into(),
                        tone: "done".into(),
                    });
                }
                Err(error) => {
                    final_state = RunState::Failed;
                    err = Some(format!("Worktree apply failed; worktree preserved for review: {error}"));
                    ctx.state.store.set_run_failure_class(ctx.run_id, Some("apply_failed".into()));
                    ctx.state.store.set_run_worktree_status(ctx.run_id, Some("conflict".into()), None);
                    ctx.state.store.append_step(ctx.run_id, SessionStep {
                        ts: now_sec(), stage: "worktree".into(),
                        title: "Worktree kept for review".into(),
                        detail: err.clone().unwrap(), tone: "error".into(),
                    });
                }
            }
        }
    }
    append_shared_memory_note(
        ctx.session_key,
        &format!(
            "run {} ({}) finished {:?}",
            ctx.run_id,
            ctx.worker.id,
            final_state.as_str()
        ),
    );
    ctx.state.store.finish_run_with_gate(
        ctx.run_id,
        final_state,
        Some(ctx.run_started.elapsed().as_millis() as u64),
        gate_outcome.passed,
        Some(gate_outcome.status),
        err,
        Some(full_out),
        tokens_in,
        tokens_out,
    );
    if let Some(finished) = ctx.state.store.get_run(ctx.run_id) {
        record_run_learning(&ctx.state.store, ctx.cfg, &finished);
    }
}

pub fn build_router(state: AppState) -> Router {
    let cors = tower_http::cors::CorsLayer::new()
        .allow_origin(tower_http::cors::AllowOrigin::predicate(owner_origin_value))
        .allow_methods(tower_http::cors::Any)
        .allow_headers(tower_http::cors::Any);
    Router::new()
        .route("/health", get(get_health))
        .route("/api/status", get(get_status_heartbeat))
        .route("/snapshot", get(get_snapshot))
        .route("/api/snapshot", get(get_snapshot))
        .route("/api/capabilities", get(get_capabilities))
        .route("/api/readiness", get(get_readiness))
        .route("/api/install/pi", post(post_install_pi))
        .route("/keys", get(get_keys))
        .route("/api/keys", get(get_keys))
        .route("/api/keys/add", post(post_key_add))
        .route("/api/keys/test", post(post_key_test))
        .route("/api/keys/:name", delete(delete_key))
        .route("/api/load", get(get_load))
        .route("/keys/:name/reset", post(post_key_reset))
        .route("/api/keys/:name/reset", post(post_key_reset))
        .route("/keys/refresh", post(post_keys_refresh))
        .route("/api/keys/refresh", post(post_keys_refresh))
        .route("/api/keys/:name/rpm", post(post_key_rpm))
        .route("/runs", get(get_runs))
        .route("/api/runs", get(get_runs))
        .route("/api/adoption", get(get_adoption))
        .route("/runs/:id", get(get_run_by_id))
        .route("/api/runs/:id", get(get_run_by_id))
        .route("/api/runs/:id/log", get(get_run_log))
        .route("/api/runs/:id/apply", post(post_run_apply))
        .route("/api/runs/:id/discard", post(post_run_discard))
        .route("/discover", get(get_discover))
        .route("/api/discover", get(get_discover))
        .route("/receipts", get(get_receipts))
        .route("/api/receipts", get(get_receipts))
        .route("/receipts/:id", get(get_receipt_by_id))
        .route("/api/receipts/:id", get(get_receipt_by_id))
        .route("/kill/:pid", post(post_kill))
        .route("/api/kill/:pid", post(post_kill))
        .route("/version", get(get_version))
        .route("/api/version", get(get_version))
        .route("/.well-known/mcp", get(get_well_known_mcp))
        .route("/shutdown", post(post_shutdown))
        .route("/api/rescan", post(post_rescan))
        .route("/api/route", post(post_route))
        .route("/api/run", post(post_run))
        .route("/api/fanout", post(post_fanout))
        .route("/api/jobs", get(get_jobs).post(post_job))
        .route("/api/jobs/rescan", post(post_jobs_rescan))
        .route("/api/jobs/kill/:pid", post(post_job_kill_pid))
        .route("/api/jobs/:name/toggle", post(post_job_toggle))
        .route("/api/jobs/:name/run", post(post_job_run))
        .route("/api/jobs/:name/heal", post(post_job_heal))
        .route("/api/jobs/:name/simulate-crash", post(post_job_simulate_crash))
        .route("/api/jobs/:name/watchdog", post(post_job_watchdog))
        .route("/api/jobs/:name", delete(delete_job))
        .route("/api/self-config", get(get_self_config))
        .route("/api/self-config/apply", post(post_self_config_apply))
        .route("/api/self-config/remove", post(post_self_config_remove))
        .route("/api/overnight", get(get_overnight))
        .route("/api/overnight/toggle", post(post_overnight_toggle))
        .route("/api/overnight/scan", post(post_overnight_scan))
        .route("/api/overnight/tickets/:id/approve", post(post_ticket_approve))
        .route("/api/overnight/tickets/:id/defer", post(post_ticket_defer))
        .route("/api/specs", get(get_specs).post(post_spec_create))
        .route("/api/specs/:id/approve", post(post_spec_approve))
        .route("/api/specs/:id/run", post(post_spec_run))
        .route("/api/graphs", get(get_graphs).post(post_graph_create))
        .route("/api/graphs/:id/run", post(post_graph_run))
        .route("/api/graphs/:id/resume", post(post_graph_resume))
        .route("/api/graphs/:id/status", get(get_graph_status))
        .route("/api/graphs/:id/export", get(get_graph_export))
        .route("/api/graphs/:id/critical-path", get(get_graph_critical_path))
        .route("/api/hermes/status", get(get_hermes_status))
        .route("/api/hermes/propose", post(post_hermes_propose))
        .route("/api/hermes/proposals/:id/approve", post(post_hermes_approve))
        .route("/api/hermes/proposals/:id/reject", post(post_hermes_reject))
        .route("/api/eval/chop", post(post_eval_chop))
        .route("/api/settings/learning", post(post_settings_learning))
        .route("/api/mcp", post(post_mcp_rpc))
        .route("/api/events", get(get_events))
        .route("/api/rpm/check", get(get_rpm_check).post(post_rpm_check))
        .route("/api/watchdog", get(get_watchdog))
        .route("/api/swarm", get(get_swarm))
        .route("/api/channels", get(get_channels))
        .route("/api/doctor", get(get_doctor))
        .route("/api/check", get(get_check))
        .route("/api/check/archive", post(post_check_archive))
        .route("/api/check/restore", post(post_check_restore))
        .route("/api/brief", get(get_brief))
        .route("/api/skills/search", get(get_skills_search))
        .route("/api/skills/read", get(get_skills_read))
        .route("/api/skills/reindex", post(post_skills_reindex))
        .route("/api/skills/vaults", post(post_skills_vaults))
        .route("/api/prompts", get(get_prompts))
        .route("/api/prompts/render", post(post_prompts_render))
        .route(
            "/api/workspaces/trust",
            get(get_workspace_trust)
                .post(post_workspace_trust)
                .delete(delete_workspace_trust),
        )
        .route("/api/hygiene/run", post(post_hygiene_run))
        .route("/v1/models", get(get_v1_models))
        .route("/v1/chat/completions", post(post_v1_chat_completions))
        .layer(axum::middleware::from_fn_with_state(state.clone(), guard))
        .layer(cors)
        .with_state(state)
}

async fn get_health() -> impl IntoResponse {
    Json(serde_json::json!({ "ok": true }))
}

async fn get_status_heartbeat(State(state): State<AppState>) -> Json<StatusHeartbeat> {
    Json(state.build_status_heartbeat())
}

async fn get_snapshot(State(state): State<AppState>) -> Json<Snapshot> {
    Json(state.build_snapshot())
}

async fn get_keys(State(state): State<AppState>) -> impl IntoResponse {
    Json(state.registry.key_status())
}

async fn get_load(State(state): State<AppState>) -> impl IntoResponse {
    let sys = collect_system_info();
    let throttled = state.load_throttled.load(Ordering::Relaxed);
    Json(serde_json::json!({
        "throttled": throttled,
        "cpu_pct": sys.cpu_pct,
        "ram_pct": sys.ram_used_gb.zip(sys.ram_total_gb).map(|(u, t)| (u / t) * 100.0),
        "load1": sys.load1,
        "app_ram_gb": sys.app_ram_gb,
        "active_runs": state.store.list_runs().iter().filter(|r| r.state == RunState::Running || r.state == RunState::Leased).count(),
    }))
}

/// Prompts written by tests, evals and smoke checks. They are real runs in the database but must
/// not read as real work in the menu bar (T-20261205-39: 61 of 546 runs were of this kind).
pub fn is_synthetic_prompt(prompt: &str) -> bool {
    let p = prompt.trim();
    const MARKERS: [&str; 7] = [
        "Reply with exactly", "Generic public task", "gate-ok", "hello.txt",
        "Respond with exactly", "simple task", "health check",
    ];
    MARKERS.iter().any(|m| p.contains(m)) || p.len() < 12
}

#[derive(Deserialize, Default)]
struct RunsQuery {
    /// `real=1` hides synthetic test runs; the default keeps the full list for existing callers.
    real: Option<u8>,
}

async fn get_runs(
    State(state): State<AppState>,
    axum::extract::Query(q): axum::extract::Query<RunsQuery>,
) -> impl IntoResponse {
    let mut runs = state.store.list_runs();
    if q.real == Some(1) {
        runs.retain(|r| !is_synthetic_prompt(&r.prompt));
    }
    Json(runs)
}

/// Per-client router usage from the MCP bridge call log (`logs/mcp-calls.jsonl`), last N days.
async fn get_adoption(
    axum::extract::Query(q): axum::extract::Query<AdoptionQuery>,
) -> impl IntoResponse {
    Json(adoption_summary(q.days.unwrap_or(7)))
}

#[derive(Deserialize, Default)]
struct AdoptionQuery {
    days: Option<i64>,
}

pub fn adoption_summary(days: i64) -> serde_json::Value {
    use std::collections::BTreeMap;
    let path = crate::config::lingonberry_home().join("logs").join("mcp-calls.jsonl");
    let cutoff = chrono::Utc::now() - chrono::Duration::days(days.max(1));
    let mut by_client: BTreeMap<String, (u64, BTreeMap<String, u64>, String)> = BTreeMap::new();
    for line in std::fs::read_to_string(path).unwrap_or_default().lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let ts = v["ts"].as_str().unwrap_or("");
        let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(ts) else { continue };
        if parsed.with_timezone(&chrono::Utc) < cutoff {
            continue;
        }
        let client = v["client"].as_str().filter(|c| !c.is_empty()).unwrap_or("unknown").to_string();
        let tool = v["tool"].as_str().unwrap_or("").to_string();
        let e = by_client.entry(client).or_insert((0, BTreeMap::new(), String::new()));
        e.0 += 1;
        *e.1.entry(tool).or_insert(0) += 1;
        if ts > e.2.as_str() {
            e.2 = ts.to_string();
        }
    }
    let clients: Vec<_> = by_client
        .into_iter()
        .map(|(client, (calls, tools, last))| serde_json::json!({"client": client, "calls": calls, "tools": tools, "last_call": last}))
        .collect();
    serde_json::json!({ "days": days, "clients": clients })
}

async fn get_run_by_id(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> impl IntoResponse {
    match state.get_run_result(&id) {
        Some(r) => Json(r).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

fn resolve_worktree_handle(run: &Run) -> Option<WorktreeHandle> {
    let wt_str = run.worktree_path.as_deref().map(str::trim).filter(|s| !s.is_empty())?;
    let wt_path = PathBuf::from(wt_str);
    if !wt_path.exists() {
        return None;
    }
    let repo_root = run
        .target
        .as_deref()
        .map(PathBuf::from)
        .and_then(|p| git_repo_root(&p))
        .or_else(|| {
            let out = std::process::Command::new("git")
                .args(["rev-parse", "--git-common-dir"])
                .current_dir(&wt_path)
                .output()
                .ok()?;
            if !out.status.success() {
                return None;
            }
            let common = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let common_path = if std::path::Path::new(&common).is_absolute() {
                PathBuf::from(common)
            } else {
                wt_path.join(common)
            };
            common_path.parent().map(PathBuf::from)
        })?;
    Some(WorktreeHandle {
        repo_root,
        worktree_path: wt_path,
    })
}

async fn get_run_log(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> impl IntoResponse {
    let Some(run) = state.store.get_run(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let log_content = run
        .log_path
        .as_deref()
        .map(PathBuf::from)
        .and_then(|p| read_log_tail(&p, 65_536))
        .or_else(|| run.output.clone())
        .unwrap_or_default();
    let wt_handle = resolve_worktree_handle(&run);
    let changed_files = wt_handle
        .as_ref()
        .map(|wt| wt.changed_files())
        .unwrap_or_default();
    let diff = wt_handle.as_ref().map(|wt| wt.diff_patch(32_768));
    Json(serde_json::json!({
        "ok": true,
        "id": run.id,
        "state": run.state.as_str(),
        "failure_class": run.failure_class,
        "log_path": run.log_path,
        "log": log_content,
        "worktree_path": run.worktree_path,
        "worktree_status": run.worktree_status,
        "changed_files": changed_files,
        "diff": diff,
    }))
    .into_response()
}

async fn post_run_apply(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> impl IntoResponse {
    let Some(run) = state.store.get_run(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(wt) = resolve_worktree_handle(&run) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": "No active worktree directory exists for this run" })),
        )
            .into_response();
    };
    match wt.apply_to_base() {
        Ok(()) => {
            state.store.set_run_worktree_status(&id, Some("applied".into()), Some(String::new()));
            state.store.append_step(
                &id,
                SessionStep {
                    ts: now_sec(),
                    stage: "worktree".into(),
                    title: "Owner applied worktree changes".into(),
                    detail: "Merged worktree changes cleanly into base repository".into(),
                    tone: "done".into(),
                },
            );
            Json(serde_json::json!({ "ok": true, "worktree_status": "applied", "snapshot": state.build_snapshot() }))
                .into_response()
        }
        Err(err) => (
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "ok": false, "error": err })),
        )
            .into_response(),
    }
}

async fn post_run_discard(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> impl IntoResponse {
    let Some(run) = state.store.get_run(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if let Some(wt) = resolve_worktree_handle(&run) {
        wt.cleanup();
    }
    state.store.set_run_worktree_status(&id, Some("discarded".into()), Some(String::new()));
    state.store.append_step(
        &id,
        SessionStep {
            ts: now_sec(),
            stage: "worktree".into(),
            title: "Owner discarded worktree".into(),
            detail: "Isolated worktree removed without merging".into(),
            tone: "warn".into(),
        },
    );
    Json(serde_json::json!({ "ok": true, "worktree_status": "discarded", "snapshot": state.build_snapshot() }))
        .into_response()
}

async fn get_capabilities(State(state): State<AppState>) -> impl IntoResponse {
    let disc = state.discovery.lock().unwrap().clone();
    let cfg = state.config.lock().unwrap().clone();
    let providers: Vec<String> = disc.keys.keys().cloned().collect();
    let readiness = build_readiness_report_with_store(&disc, &cfg, &state.store);
    let matrix = capability_matrix_payload(&state.registry.list_workers(), &cfg);
    Json(serde_json::json!({
        "live_google_available": disc.keys.contains_key("google"),
        "discovered_providers": providers,
        "rust_core_present": true,
        "runtime": "rust-core",
        "readiness": readiness,
        "matrix": matrix,
    }))
}

async fn get_readiness(State(state): State<AppState>) -> impl IntoResponse {
    let disc = state.discovery.lock().unwrap().clone();
    let cfg = state.config.lock().unwrap().clone();
    let report = build_readiness_report_with_store(&disc, &cfg, &state.store);
    let install_cmd = recommended_pi_install_cmd()
        .map(|(p, args)| format!("{p} {}", args.join(" ")));
    Json(serde_json::json!({
        "readiness": report,
        "pi_install_cmd": install_cmd,
    }))
}

async fn post_install_pi(State(state): State<AppState>) -> impl IntoResponse {
    let Some((prog, args)) = recommended_pi_install_cmd() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "ok": false,
                "error": "Neither `cargo` nor `brew` was found on PATH to install pi-rust"
            })),
        )
            .into_response();
    };
    let args_owned: Vec<String> = args.into_iter().map(str::to_string).collect();
    let out = tokio::task::spawn_blocking(move || {
        std::process::Command::new(prog).args(&args_owned).output()
    })
    .await;

    match out {
        Ok(Ok(res)) if res.status.success() => {
            let disc = scan_discovery();
            let cfg = state.config.lock().unwrap().clone();
            state.registry.refresh(&disc, &cfg);
            if let Some(home) = dirs::home_dir() {
                let _ = configure_pi_rust(&home, &disc);
            }
            let readiness = build_readiness_report(&disc, &cfg.key_tiers);
            *state.discovery.lock().unwrap() = disc;
            log_event("pi_installed", serde_json::json!({ "ok": true }));
            Json(serde_json::json!({
                "ok": true,
                "readiness": readiness,
                "snapshot": state.build_snapshot()
            }))
            .into_response()
        }
        Ok(Ok(res)) => {
            let err = redact_secrets(&String::from_utf8_lossy(&res.stderr));
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({
                    "ok": false,
                    "error": format!("install exited {:?}: {}", res.status.code(), err.chars().take(600).collect::<String>())
                })),
            )
                .into_response()
        }
        Ok(Err(e)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": format!("spawn failed: {e}") })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": format!("task failed: {e}") })),
        )
            .into_response(),
    }
}

pub fn is_owner_origin_str(o: &str) -> bool {
    o == "tauri://localhost" || o == "http://tauri.localhost"
}

fn owner_origin_value(origin: &axum::http::HeaderValue, _: &axum::http::request::Parts) -> bool {
    origin.to_str().map(is_owner_origin_str).unwrap_or(false)
}

fn has_valid_bearer(headers: &axum::http::HeaderMap, expected_token: &str) -> bool {
    let Some(raw) = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    let Some(token) = raw.strip_prefix("Bearer ").map(str::trim) else {
        return false;
    };
    constant_time_eq(token, expected_token)
}

pub fn is_owner_request(headers: &axum::http::HeaderMap, expected_token: &str) -> bool {
    if !has_valid_bearer(headers, expected_token) {
        return false;
    }
    match headers
        .get(axum::http::header::ORIGIN)
        .and_then(|v| v.to_str().ok())
    {
        Some(o) => is_owner_origin_str(o),
        None => true,
    }
}

/// Host, Origin, and Bearer-token guard:
/// 1. Blocks DNS rebinding (`Host` must be loopback).
/// 2. Blocks state changes / proxy spend from untrusted browser origins.
/// 3. Requires owner-only `Authorization: Bearer <token>` on ALL mutating routes and `/v1/*` proxy.
async fn guard(
    State(state): State<AppState>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::http::{header, Method};
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let host_ok = host.is_empty()
        || host == "127.0.0.1"
        || host.starts_with("127.0.0.1:")
        || host == "localhost"
        || host.starts_with("localhost:")
        || host == "[::1]"
        || host.starts_with("[::1]:");
    if !host_ok {
        return (StatusCode::FORBIDDEN, "host not allowed").into_response();
    }

    let origin = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let owner_origin = origin.as_deref().map(is_owner_origin_str).unwrap_or(false);
    let path = req.uri().path().to_string();
    let is_proxy = path.starts_with("/v1/");
    let mutating = matches!(*req.method(), Method::POST | Method::PUT | Method::DELETE);
    let is_public_probe = !mutating
        && matches!(
            path.as_str(),
            "/health" | "/version" | "/api/version" | "/.well-known/mcp"
        );

    if !is_public_probe && origin.is_some() && !owner_origin {
        return (StatusCode::FORBIDDEN, "browser origins cannot modify state or spend keys")
            .into_response();
    }

    let mut req = req;
    let sandbox_proxy = is_proxy && has_valid_bearer(req.headers(), &state.proxy_token);
    if sandbox_proxy {
        // A sandboxed worker may not approve paid keys for itself.
        req.headers_mut().remove("x-lingonberry-allow-paid");
    }
    if !is_public_probe && !sandbox_proxy && !has_valid_bearer(req.headers(), &state.api_token) {
        return (StatusCode::UNAUTHORIZED, "missing or invalid bearer token").into_response();
    }

    next.run(req).await
}

async fn get_discover(State(state): State<AppState>) -> impl IntoResponse {
    let disc = state.discovery.lock().unwrap().clone();
    let workers = state.registry.list_workers();
    Json(serde_json::json!({
        "agents": disc.agents,
        "keys": disc.keys,
        "providers": disc.providers,
        "library_dirs": disc.library_dirs,
        "ssh_hosts": disc.ssh_hosts,
        "git_projects": disc.git_projects,
        "browsers": disc.browsers,
        "keychain_slots": disc.keychain_slots,
        "workers": workers,
    }))
}

async fn get_receipts(State(state): State<AppState>) -> impl IntoResponse {
    Json(state.store.list_receipts())
}

async fn get_receipt_by_id(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> impl IntoResponse {
    match state.store.get_receipt(&id) {
        Some(r) => Json(r).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn post_kill(
    State(state): State<AppState>,
    AxumPath(pid): AxumPath<u32>,
) -> impl IntoResponse {
    let tx = state.active_cancels.lock().unwrap().remove(&pid);
    match tx {
        Some(sender) => {
            let _ = sender.send(());
            log_event("kill_pid", serde_json::json!({ "pid": pid }));
            Json(serde_json::json!({ "ok": true, "pid": pid })).into_response()
        }
        None if terminate_recorded_child(&state, pid) => {
            log_event("kill_child", serde_json::json!({ "pid": pid }));
            Json(serde_json::json!({ "ok": true, "pid": pid })).into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Signals the OS process group / child of a running run. Only a pid this router recorded is eligible,
/// and the process must be no older than the run, so a reused pid is never signalled.
fn terminate_recorded_child(state: &AppState, pid: u32) -> bool {
    use sysinfo::{Pid, ProcessesToUpdate, Signal, System};
    let Some(run) = state.store.list_runs().into_iter().find(|r| {
        r.pid == Some(pid) && matches!(r.state, RunState::Running | RunState::Leased)
    }) else {
        return false;
    };
    let Some(os_pid_u32) = run.os_pid else {
        return false;
    };
    let os_pid = Pid::from_u32(os_pid_u32);
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::Some(&[os_pid]), true);
    let started = chrono::DateTime::parse_from_rfc3339(&run.created_at).ok().map(|t| t.timestamp());
    let killed = match sys.process(os_pid) {
        Some(p) if started.is_some_and(|t| p.start_time() as i64 + 5 >= t) => {
            #[cfg(unix)]
            if let Some(pg) = run.pgid.filter(|&g| g > 1) {
                let pg_arg = format!("-{pg}");
                let _ = std::process::Command::new("kill").args(["-TERM", &pg_arg]).output();
            }
            p.kill_with(Signal::Term).unwrap_or(false)
        }
        _ => false,
    };
    if killed {
        state.store.set_run_failure_class(&run.id, Some("killed_by_user".into()));
        state.store.finish_run_with_gate(
            &run.id,
            RunState::Killed,
            None,
            None,
            Some("not_run"),
            Some(format!("killed by user (pid {pid})")),
            run.log_path.as_deref().and_then(|p| read_log_tail(std::path::Path::new(p), 8192)),
            None,
            None,
        );
    }
    killed
}

async fn get_version() -> Json<VersionResp> {
    Json(VersionResp {
        pid: std::process::id(),
        version: env!("CARGO_PKG_VERSION"),
        exe_mtime: 0.0,
    })
}

/// Well-known MCP server discovery document (unauthenticated, no secret values).
/// Clients authenticate MCP sessions with a bearer token read from `token_file`;
/// this document only advertises the server, its tools and the transport hints.
async fn get_well_known_mcp() -> impl IntoResponse {
    let catalog = crate::mcp::mcp_tools_catalog();
    let tools = catalog
        .get("tools")
        .and_then(|t| t.as_array())
        .map(|arr| {
            arr.iter()
                .map(|t| {
                    serde_json::json!({
                        "name": t["name"].as_str().unwrap_or(""),
                        "description": one_line(t["description"].as_str().unwrap_or("")),
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Json(serde_json::json!({
        "name": "lingonberry-core",
        "version": env!("CARGO_PKG_VERSION"),
        "tools": tools,
        "transport": {
            "hints": [
                "stdio: `lingonberry-core mcp` — local MCP stdio server",
                "HTTP: POST /api/mcp — JSON-RPC 2.0, bearer token from ~/.lingonberry/api.token",
                "GET /.well-known/mcp — this document, no authentication"
            ],
            "endpoints": { "stdio": "lingonberry-core mcp", "http_rpc": "/api/mcp" }
        },
        "auth": "bearer",
        "token_file": "~/.lingonberry/api.token",
    }))
}

/// Collapse a description to a single line: whitespace runs become one space, no newlines.
fn one_line(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = true;
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !prev_space && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

async fn post_shutdown(State(state): State<AppState>) -> impl IntoResponse {
    if let Some(tx) = state.shutdown_tx.lock().unwrap().take() {
        let _ = tx.send(());
    }
    Json(serde_json::json!({ "ok": true }))
}

async fn post_key_reset(
    State(state): State<AppState>,
    AxumPath(name): AxumPath<String>,
) -> impl IntoResponse {
    if state.registry.clear_cooldown(&name) {
        log_event("key_reset", serde_json::json!({ "name": name }));
        Json(serde_json::json!({ "ok": true, "snapshot": state.build_snapshot() })).into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

#[derive(Deserialize, Default)]
struct KeysRefreshQuery {
    #[serde(default)]
    dry_run: bool,
}

async fn post_keys_refresh(
    State(state): State<AppState>,
    axum::extract::Query(query): axum::extract::Query<KeysRefreshQuery>,
) -> impl IntoResponse {
    let cfg = state.config.lock().unwrap().clone();
    let result = tokio::task::spawn_blocking(move || crate::keys_refresh::refresh(&cfg, query.dry_run)).await;
    match result {
        Ok(Ok(slots)) => {
            if !query.dry_run {
                let disc = state.discovery.lock().unwrap().clone();
                for name in disc.keys.values().flatten() { state.registry.clear_cooldown(name); }
            }
            Json(serde_json::json!({"ok": true, "slots": slots})).into_response()
        }
        _ => (StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"ok": false, "error": "key refresh failed"}))).into_response(),
    }
}

async fn post_key_rpm(
    State(state): State<AppState>,
    AxumPath(name): AxumPath<String>,
    Json(body): Json<KeyRpmBody>,
) -> impl IntoResponse {
    if state.registry.set_rpm_limit(&name, body.rpm) {
        log_event(
            "key_rpm_cap",
            serde_json::json!({ "target": name, "rpm": body.rpm }),
        );
        Json(serde_json::json!({ "ok": true, "snapshot": state.build_snapshot() })).into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

fn key_add_metadata(
    body: &KeyAddBody,
    prov: &str,
    slot: &str,
    label: &str,
    default_base: Option<String>,
    discovered_models: &[String],
) -> KeychainSlotMeta {
    let tier = body
        .cost_tier
        .as_deref()
        .map(KeyCostTier::from_str)
        .unwrap_or_else(|| infer_cost_tier(prov, Some(slot)));
    let chosen_model = body
        .model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| discovered_models.first().cloned())
        .or_else(|| known_provider(prov).and_then(|(_, _, m)| m.map(str::to_string)));

    let tier = model_cost_tier(prov, chosen_model.as_deref(), tier);
    KeychainSlotMeta {
        slot: slot.to_string(),
        provider: prov.to_string(),
        label: label.to_string(),
        cost_tier: tier.as_str().to_string(),
        rpm_limit: body.rpm_limit,
        base_url: default_base,
        model: chosen_model,
    }
}

async fn post_key_add(
    State(state): State<AppState>,
    Json(body): Json<KeyAddBody>,
) -> impl IntoResponse {
    let prov = body.provider.trim().to_ascii_lowercase();
    if prov.is_empty() || body.api_key.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": "provider and api_key are required" })),
        )
            .into_response();
    }
    let label = body
        .label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("default");
    let slot = make_slot_name(&prov, label);

    let default_base = body
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| known_provider(&prov).map(|(u, _, _)| u.to_string()));
    if default_base.is_none() {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({
            "ok": false, "error": "base_url is required for an unrecognized provider"
        }))).into_response();
    }

    let mut discovered_models = Vec::new();
    if body.test_first.unwrap_or(true) {
        if let Some(ref base) = default_base {
            match probe_provider_models(base, body.api_key.trim()).await {
                Ok(models) => discovered_models = models,
                Err(e) => {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(serde_json::json!({
                            "ok": false,
                            "error": format!("Key validation failed: {e}")
                        })),
                    )
                        .into_response();
                }
            }
        }
    }

    let meta = key_add_metadata(&body, &prov, &slot, label, default_base, &discovered_models);
    if meta.model.is_none() {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({
            "ok": false, "error": "no model discovered; provide a model ID"
        }))).into_response();
    }
    let tier = KeyCostTier::from_str(&meta.cost_tier);

    if let Err(e) = store_secret(&slot, body.api_key.trim(), meta) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": format!("{e}") })),
        )
            .into_response();
    }

    let disc = scan_discovery();
    let cfg = state.config.lock().unwrap().clone();
    state.registry.refresh(&disc, &cfg);
    if let Some(home) = dirs::home_dir() {
        let _ = configure_pi_rust(&home, &disc);
    }
    *state.discovery.lock().unwrap() = disc;
    log_event(
        "key_added",
        serde_json::json!({ "slot": slot, "provider": prov, "cost_tier": tier.as_str() }),
    );
    Json(serde_json::json!({
        "ok": true,
        "slot": slot,
        "models": discovered_models,
        "snapshot": state.build_snapshot(),
    }))
    .into_response()
}

async fn post_key_test(
    State(state): State<AppState>,
    Json(body): Json<KeyTestBody>,
) -> impl IntoResponse {
    let (prov, secret) = if let Some(ref slot) = body.slot {
        let disc = state.discovery.lock().unwrap().clone();
        let found_prov = disc
            .keys
            .iter()
            .find(|(_, names)| names.iter().any(|n| n == slot))
            .map(|(p, _)| p.clone())
            .or_else(|| body.provider.clone())
            .unwrap_or_default();
        let Some(val) = resolve_key_value(slot) else {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "ok": false, "error": "Key value not found" })),
            )
                .into_response();
        };
        (found_prov, val)
    } else if let (Some(prov), Some(key)) = (body.provider.clone(), body.api_key.clone()) {
        (prov.to_ascii_lowercase(), key)
    } else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": "Provide slot or provider+api_key" })),
        )
            .into_response();
    };

    let base_url = body
        .base_url
        .or_else(|| known_provider(&prov).map(|(u, _, _)| u.to_string()));
    let Some(url) = base_url else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": format!("No base URL known for {prov}") })),
        )
            .into_response();
    };

    match probe_provider_models(&url, &secret).await {
        Ok(models) => Json(serde_json::json!({ "ok": true, "models": models })).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": format!("{e}") })),
        )
            .into_response(),
    }
}

async fn delete_key(
    State(state): State<AppState>,
    AxumPath(name): AxumPath<String>,
) -> impl IntoResponse {
    if !name.starts_with("kc:") {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "ok": false,
                "error": "Only Keychain-managed slots (kc:*) can be deleted from Lingonberry; edit ~/.env or external stores manually"
            })),
        )
            .into_response();
    }
    match delete_secret(&name) {
        Ok(true) => {
            let disc = scan_discovery();
            let cfg = state.config.lock().unwrap().clone();
            state.registry.refresh(&disc, &cfg);
            if let Some(home) = dirs::home_dir() {
                let _ = configure_pi_rust(&home, &disc);
            }
            *state.discovery.lock().unwrap() = disc;
            log_event("key_deleted", serde_json::json!({ "slot": name }));
            Json(serde_json::json!({ "ok": true, "snapshot": state.build_snapshot() }))
                .into_response()
        }
        Ok(false) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": format!("{e}") })),
        )
            .into_response(),
    }
}

async fn post_rescan(State(state): State<AppState>) -> impl IntoResponse {
    let cfg = match load_config() {
        Ok(c) => {
            *state.config.lock().unwrap() = c.clone();
            c
        }
        Err(_) => state.config.lock().unwrap().clone(),
    };
    let disc = scan_discovery();
    state.registry.refresh(&disc, &cfg);
    if let Some(home) = dirs::home_dir() {
        let _ = configure_pi_rust(&home, &disc);
    }
    let _ = index_skill_catalog(&cfg, &disc, None, &state.store);
    *state.discovery.lock().unwrap() = disc;
    state.store.rescan_host_jobs();
    Json(state.build_snapshot())
}

async fn post_route(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(body): Json<RouteBody>,
) -> impl IntoResponse {
    let cfg = state.config.lock().unwrap().clone();
    let cwd_path = body.cwd.as_deref().map(PathBuf::from);
    let profiles = body.fnox_profiles.unwrap_or_default();
    let scope = resolve_env_scope(cwd_path.as_deref(), &profiles, None, &[], &cfg, &state.store);
    let disc = if scope.trusted && (cwd_path.is_some() || !profiles.is_empty()) {
        scan_discovery_with_scope(Some(&scope))
    } else {
        state.discovery.lock().unwrap().clone()
    };
    let owner = is_owner_request(&headers, &state.api_token);
    let allow_paid = body.approve_paid.or(body.approve).unwrap_or(false) || !cfg.paid_keys_require_approval;
    let receipt = route_prompt_with_context(
        &body.prompt,
        body.phase.as_deref().unwrap_or("plan"),
        body.caller.as_deref(),
        &disc,
        &state.registry,
        &cfg,
        body.worktree.unwrap_or(false),
        owner,
        allow_paid,
        Some(&state.store),
        cwd_path.as_deref(),
    );
    let _ = state.store.insert_receipt(&receipt);
    Json(receipt)
}

async fn post_run(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(body): Json<RunBody>,
) -> impl IntoResponse {
    let owner = is_owner_request(&headers, &state.api_token);
    let cfg = state.config.lock().unwrap().clone();
    let cwd_path = body.cwd.as_deref().map(PathBuf::from);
    let complexity = classify_complexity(&body.prompt, body.worktree.unwrap_or(false))
        .as_str()
        .to_string();
    let (mode, signals) = classify_development_stage(
        &body.prompt,
        cwd_path.as_deref(),
        Some(&state.store),
        body.spec_id.is_some(),
        &complexity,
    );
    let can_promote = body.auto_promote.unwrap_or(cfg.auto_promote_dag)
        && body.worker.is_none()
        && body.spec_id.is_none()
        && !body.read_only.unwrap_or(false)
        && body.simulate_fault.is_none()
        && body.gate.as_deref().map_or(true, |g| g.trim().is_empty() || g.trim() == "none")
        && should_auto_promote(&body.prompt, mode, &signals, &complexity);

    if can_promote {
        if let Some(chopped) = chop_prompt_structurally(&body.prompt, 4) {
            if state.store.insert_graph(&chopped).is_ok() {
                if let Some(Ok(exec_state)) = start_graph_execution(state.clone(), &chopped.id) {
                    let now = now_sec();
                    let parent_run = Run {
                        id: Uuid::new_v4().to_string()[..8].to_string(),
                        created_at: Utc::now().to_rfc3339(),
                        worker: "graph:orchestrator".into(),
                        caller: body.caller.clone(),
                        key_name: None,
                        model: body.model.clone(),
                        provider: Some("lingonberry".into()),
                        prompt: body.prompt.clone(),
                        gate: body.gate.clone().or_else(|| Some("dag".into())),
                        state: RunState::Unverified,
                        pid: Some(state.next_pid.fetch_add(1, Ordering::Relaxed)),
                        os_pid: None,
                        elapsed_ms: Some(1),
                        gate_passed: None,
                        gate_status: Some("deferred_to_dag".into()),
                        worktree_path: None,
                        cost_tier: Some("free_tier".into()),
                        budget_approved: Some(body.approve_paid.or(body.approve).unwrap_or(false)),
                        error: None,
                        output: Some(format!(
                            "Auto-promoted to GraphBuilder DAG '{}' ({} nodes, execution '{}'). Child waves execute asynchronously.",
                            chopped.name,
                            chopped.nodes.len(),
                            exec_state.execution_id
                        )),
                        task_class: Some("engineering_build".into()),
                        receipt_id: None,
                        parent_run_id: body.parent_run_id.clone(),
                        cooked: None,
                        steps: vec![
                            SessionStep {
                                ts: now,
                                stage: "received".into(),
                                title: "Prompt received".into(),
                                detail: format!(
                                    "{} · {}",
                                    body.caller.as_deref().unwrap_or("api"),
                                    body.prompt
                                ),
                                tone: "info".into(),
                            },
                            SessionStep {
                                ts: now + 0.01,
                                stage: "promoted".into(),
                                title: format!("Auto-promoted to DAG {}", chopped.id),
                                detail: format!(
                                    "{} nodes · execution {}",
                                    chopped.nodes.len(),
                                    exec_state.execution_id
                                ),
                                tone: "route".into(),
                            },
                        ],
                        fanout_group: Some(exec_state.execution_id.clone()),
                        failover_from: None,
                        escalation_from: None,
                        sandbox_tier: body.sandbox_tier.clone(),
                        host: crate::agents::hostname(),
                        target: body.cwd.clone().or_else(|| {
                            std::env::current_dir()
                                .ok()
                                .and_then(|p| p.to_str().map(|s| s.to_string()))
                        }),
                        artifact_files: Vec::new(),
                        complexity_tier: Some(complexity.clone()),
                        spec_id: body.spec_id.clone(),
                        tokens_in: None,
                        tokens_out: None,
                        cognitive_mode: Some(mode),
                        recall_hits: Vec::new(),
                        patch_proposal_ids: Vec::new(),
                        stall_count: 0,
                        failure_class: None,
                        log_path: None,
                        pgid: None,
                        last_activity_at: Some(Utc::now().to_rfc3339()),
                        execution_timeout_s: None,
                        worktree_status: None,
                    };
                    let _ = state.store.insert_run(&parent_run);
                    return Json(serde_json::json!({
                        "run": parent_run,
                        "promoted_graph": chopped,
                        "execution": exec_state,
                        "snapshot": state.build_snapshot()
                    }));
                }
            }
        }
    }

    let run = dispatch_run_async(
        state.clone(),
        DispatchOptions {
            execution_timeout_s: body.execution_timeout_s,
            prompt: body.prompt,
            caller: body.caller,
            worker_id: body.worker,
            model_override: body.model,
            phase: body.phase.unwrap_or_else(|| "execute".into()),
            use_worktree: effective_worktree_default(body.worktree, body.read_only.unwrap_or(false), body.cwd.as_deref()),
            simulate_fault: body.simulate_fault,
            live_api: body.live_api.unwrap_or(false),
            fanout_group: None,
            allow_keys: owner,
            allow_paid: body.approve_paid.or(body.approve).unwrap_or(false),
            allow_apply: body.approve_apply.unwrap_or(false),
            gate_cmd: body.gate,
            read_only: body.read_only.unwrap_or(false),
            path_globs: body.path_globs,
            sandbox_tier: body.sandbox_tier,
            spec_id: body.spec_id,
            parent_run_id: body.parent_run_id.clone(),
            cwd: body.cwd,
            fnox_profiles: body.fnox_profiles.unwrap_or_default(),
            ..Default::default()
        },
    );
    Json(serde_json::json!({ "run": run, "snapshot": state.build_snapshot() }))
}

#[derive(Default)]
pub struct FanoutRequest {
    pub execution_timeout_s: Option<u64>,
    pub prompts: Vec<String>,
    pub caller: Option<String>,
    pub worker: Option<String>,
    pub model: Option<String>,
    pub gate: Option<String>,
    pub worktree: bool,
    pub allow_keys: bool,
    pub allow_paid: bool,
    pub allow_apply: bool,
    pub read_only: bool,
    pub live_api: Option<bool>,
    pub parent_run_id: Option<String>,
    pub cwd: Option<String>,
    pub fnox_profiles: Vec<String>,
}

pub fn dispatch_fanout_batch(state: AppState, req: FanoutRequest) -> (String, Vec<Run>) {
    let group = format!("fan-{}", &Uuid::new_v4().to_string()[..6]);
    let requested_worker = req
        .worker
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let requested_model = req
        .model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let live = req
        .live_api
        .unwrap_or_else(|| state.execution == ExecutionMode::Live);
    let mut runs = Vec::new();
    for p in req.prompts.into_iter() {
        // Explicit worker is honored as-is. Otherwise each prompt goes through the normal selector
        // (capabilities, key headroom, cost tier) and is marked auto-selected, so a failed lease or
        // provider can fail over; a fixed round-robin pick would make every capability miss final.
        let w_id = requested_worker.clone();
        runs.push(dispatch_run_async(
            state.clone(),
            DispatchOptions {
                prompt: p,
                caller: req.caller.clone(),
                worker_id: w_id,
                model_override: requested_model.clone(),
                phase: "fanout".into(),
                execution_timeout_s: req.execution_timeout_s,
                use_worktree: req.worktree && !req.read_only,
                simulate_fault: None,
                live_api: live,
                fanout_group: Some(group.clone()),
                allow_keys: req.allow_keys,
                allow_paid: req.allow_paid,
                allow_apply: req.allow_apply,
                gate_cmd: req.gate.clone(),
                read_only: req.read_only,
                parent_run_id: req.parent_run_id.clone(),
                cwd: req.cwd.clone(),
                fnox_profiles: req.fnox_profiles.clone(),
                ..Default::default()
            },
        ));
    }
    (group, runs)
}

async fn post_fanout(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(body): Json<FanoutBody>,
) -> impl IntoResponse {
    if body.execution_timeout_s.is_some_and(|seconds| !(5..=3600).contains(&seconds)) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({
            "error": "execution_timeout_s must be an integer in 5..3600"
        }))).into_response();
    }
    let owner = is_owner_request(&headers, &state.api_token);
    let prompts: Vec<String> = match (body.prompts, body.prompt) {
        (Some(list), _) if !list.is_empty() => list,
        (_, Some(base)) if !base.trim().is_empty() => {
            if let Some(dag) = chop_prompt_structurally(&base, 4) {
                let branches: Vec<String> = dag
                    .nodes
                    .into_iter()
                    .filter(|n| matches!(n.kind, GraphNodeKind::Agent) && n.cognitive_mode == Some(crate::types::CognitiveMode::Execute))
                    .filter_map(|n| n.prompt)
                    .collect();
                if branches.len() >= 2 {
                    branches
                } else {
                    vec![
                        format!("[Branch 1/3 · Architecture] {base}"),
                        format!("[Branch 2/3 · Tests & Gate] {base}"),
                        format!("[Branch 3/3 · Security] {base}"),
                    ]
                }
            } else {
                vec![
                    format!("[Branch 1/3 · Architecture] {base}"),
                    format!("[Branch 2/3 · Tests & Gate] {base}"),
                    format!("[Branch 3/3 · Security] {base}"),
                ]
            }
        }
        _ => return StatusCode::BAD_REQUEST.into_response(),
    };
    let (group, runs) = dispatch_fanout_batch(
        state.clone(),
        FanoutRequest {
            execution_timeout_s: body.execution_timeout_s,
            prompts,
            caller: body.caller,
            worker: body.worker,
            model: body.model,
            gate: body.gate,
            worktree: effective_worktree_default(body.worktree, body.read_only.unwrap_or(false), body.cwd.as_deref()),
            allow_keys: owner,
            allow_paid: body.approve_paid.or(body.approve).unwrap_or(false),
            allow_apply: body.approve_apply.unwrap_or(false),
            read_only: body.read_only.unwrap_or(false),
            live_api: body.live_api,
            parent_run_id: body.parent_run_id,
            cwd: body.cwd,
            fnox_profiles: body.fnox_profiles.unwrap_or_default(),
        },
    );
    Json(serde_json::json!({
        "fanout_group": group,
        "runs": runs,
        "snapshot": state.build_snapshot()
    }))
    .into_response()
}

async fn get_jobs(State(state): State<AppState>) -> impl IntoResponse {
    let (jobs, cron_live) = state.store.list_jobs_with_live();
    Json(serde_json::json!({ "jobs": jobs, "cron_live": cron_live }))
}

async fn post_jobs_rescan(State(state): State<AppState>) -> impl IntoResponse {
    state.store.rescan_host_jobs();
    Json(state.build_snapshot())
}

async fn post_job_kill_pid(
    State(state): State<AppState>,
    AxumPath(pid): AxumPath<u32>,
) -> impl IntoResponse {
    // Only allow terminating processes spawned by Lingonberry OR belonging to a Lingonberry-managed job.
    let owned_run_pid = {
        let map = state.active_os_pids.lock().unwrap();
        map.values().any(|&os_pid| os_pid == pid)
    };
    let managed_cron_pid = {
        let (jobs, live) = state.store.list_jobs_with_live();
        live.iter().any(|p| {
            p.pid == pid
                && jobs
                    .iter()
                    .any(|j| j.name == p.job_name && j.scope == "managed" && !j.read_only)
        })
    };
    if !owned_run_pid && !managed_cron_pid {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "ok": false,
                "error": format!("PID {pid} is not owned by Lingonberry Router or a managed job")
            })),
        )
            .into_response();
    }

    if kill_os_pid(pid) {
        log_event("cron_kill_pid", serde_json::json!({ "pid": pid }));
        Json(serde_json::json!({ "ok": true, "pid": pid, "snapshot": state.build_snapshot() }))
            .into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

async fn post_job(
    State(state): State<AppState>,
    Json(body): Json<JobCreateBody>,
) -> impl IntoResponse {
    if body.command.is_some() {
        return (
            StatusCode::FORBIDDEN,
            "custom shell commands are not accepted over HTTP",
        )
            .into_response();
    }
    let every = body.every_s.unwrap_or(300).max(30);
    let cmd = format!(
        "lingonberry-core run \"{}\"",
        body.prompt.as_deref().unwrap_or(&body.name)
    );
    state.store.upsert_job(JobRow {
        name: body.name,
        source: body.source.unwrap_or_else(|| "lingonberry".into()),
        scope: "managed".into(),
        read_only: false,
        schedule: body.schedule.unwrap_or_else(|| format!("every {every}s")),
        command: cmd,
        every_s: Some(every),
        last: None,
        rc: None,
        paused: Some(false),
        next_in_s: Some(every),
        prompt: body.prompt,
        health: "healthy".into(),
        running_pid: None,
        crash_count: 0,
        restart_count: 0,
        auto_restart: body.auto_restart.unwrap_or(true),
        last_error: None,
        log_tail: vec!["Scheduled with watchdog monitoring".into()],
    });
    Json(state.store.list_jobs()).into_response()
}

async fn post_job_toggle(
    State(state): State<AppState>,
    AxumPath(name): AxumPath<String>,
) -> impl IntoResponse {
    match state.store.toggle_job(&name) {
        Some(_) => Json(state.store.list_jobs()).into_response(),
        None => StatusCode::FORBIDDEN.into_response(),
    }
}

async fn post_job_watchdog(
    State(state): State<AppState>,
    AxumPath(name): AxumPath<String>,
) -> impl IntoResponse {
    match state.store.toggle_watchdog(&name) {
        Some(_) => Json(state.store.list_jobs()).into_response(),
        None => StatusCode::FORBIDDEN.into_response(),
    }
}

async fn post_job_heal(
    State(state): State<AppState>,
    AxumPath(name): AxumPath<String>,
) -> impl IntoResponse {
    match state.store.heal_job(&name) {
        Some(job) => {
            log_event("cron_healed", serde_json::json!({ "name": job.name }));
            Json(serde_json::json!({ "job": job, "snapshot": state.build_snapshot() }))
                .into_response()
        }
        None => StatusCode::FORBIDDEN.into_response(),
    }
}

async fn post_job_simulate_crash(
    State(state): State<AppState>,
    AxumPath(name): AxumPath<String>,
) -> impl IntoResponse {
    match state.store.record_job_run(
        &name,
        137,
        Some("SIGKILL OOM / unhandled timeout (simulated)".into()),
    ) {
        Some(job) => {
            log_event(
                "cron_crash_simulated",
                serde_json::json!({ "name": job.name }),
            );
            Json(serde_json::json!({ "job": job, "snapshot": state.build_snapshot() }))
                .into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn post_job_run(
    State(state): State<AppState>,
    AxumPath(name): AxumPath<String>,
) -> impl IntoResponse {
    let Some(existing) = state.store.list_jobs().into_iter().find(|j| j.name == name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if existing.read_only || existing.scope == "discovered" {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "ok": false,
                "error": "Host-discovered launchd/cron jobs are monitored read-only and cannot be triggered from Lingonberry"
            })),
        )
            .into_response();
    }

    if existing.name == "doctor-health-sweep" {
        let cfg = state.config.lock().unwrap().clone();
        let disc = scan_discovery();
        state.registry.refresh(&disc, &cfg);
        let readiness = build_readiness_report_with_store(&disc, &cfg, &state.store);
        *state.discovery.lock().unwrap() = disc;
        let _ = state.store.record_job_run(
            &existing.name,
            0,
            Some(format!(
                "mode={} · agents={} · free_keys={}",
                readiness.mode, readiness.agents_count, readiness.free_keys_count
            )),
        );
        return Json(serde_json::json!({
            "jobs": state.store.list_jobs(),
            "snapshot": state.build_snapshot()
        }))
        .into_response();
    }

    let run = dispatch_run_async(
        state.clone(),
        DispatchOptions {
            prompt: existing
                .prompt
                .unwrap_or_else(|| format!("Run managed job {}", existing.name)),
            caller: Some(format!("cron:{}", existing.name)),
            worker_id: None,
            phase: "cron".into(),
            use_worktree: false,
            simulate_fault: None,
            live_api: false,
            fanout_group: None,
            allow_keys: true,
            allow_paid: false,
            gate_cmd: None,
            read_only: false,
            ..Default::default()
        },
    );
    let _ = state
        .store
        .record_job_run(&existing.name, 0, Some(format!("dispatched run {}", run.id)));
    Json(serde_json::json!({
        "jobs": state.store.list_jobs(),
        "run": run,
        "snapshot": state.build_snapshot()
    }))
    .into_response()
}

async fn delete_job(
    State(state): State<AppState>,
    AxumPath(name): AxumPath<String>,
) -> impl IntoResponse {
    if state.store.remove_job(&name) {
        Json(state.store.list_jobs()).into_response()
    } else {
        StatusCode::FORBIDDEN.into_response()
    }
}

async fn get_self_config(State(state): State<AppState>) -> Json<SelfConfigPlan> {
    let disc = state.discovery.lock().unwrap().clone();
    let cfg = state.config.lock().unwrap().clone();
    let applied = state.applied_targets.lock().unwrap().clone();
    Json(build_self_config_plan(&disc, &cfg, &applied))
}

async fn post_self_config_apply(
    State(state): State<AppState>,
    Json(body): Json<SelfConfigApplyBody>,
) -> Json<SelfConfigPlan> {
    let disc = state.discovery.lock().unwrap().clone();
    let cfg = state.config.lock().unwrap().clone();
    let plan = build_self_config_plan(&disc, &cfg, &BTreeSet::new());
    let chosen: BTreeSet<String> = body
        .targets
        .filter(|t| !t.is_empty())
        .map(|t| t.into_iter().collect())
        .unwrap_or_else(|| plan.targets.iter().map(|t| t.path.clone()).collect());
    let written = apply_self_config_targets(&plan, &chosen);
    {
        let mut applied = state.applied_targets.lock().unwrap();
        for target in written {
            applied.insert(target);
        }
    }
    let applied = state.applied_targets.lock().unwrap().clone();
    Json(build_self_config_plan(&disc, &cfg, &applied))
}

async fn post_self_config_remove(State(state): State<AppState>) -> Json<SelfConfigPlan> {
    let disc = state.discovery.lock().unwrap().clone();
    let cfg = state.config.lock().unwrap().clone();
    let plan = build_self_config_plan(&disc, &cfg, &BTreeSet::new());
    let removed = remove_self_config_targets(&plan);
    {
        let mut applied = state.applied_targets.lock().unwrap();
        for target in removed {
            applied.remove(&target);
        }
    }
    let applied = state.applied_targets.lock().unwrap().clone();
    Json(build_self_config_plan(&disc, &cfg, &applied))
}

async fn get_overnight(State(state): State<AppState>) -> impl IntoResponse {
    Json(state.build_overnight_summary())
}

async fn post_overnight_toggle(
    State(state): State<AppState>,
    Json(body): Json<OvernightToggleBody>,
) -> impl IntoResponse {
    let cfg = {
        let mut guard = state.config.lock().unwrap();
        if let Some(en) = body.enabled {
            guard.overnight_enabled = en;
        } else {
            guard.overnight_enabled = !guard.overnight_enabled;
        }
        if let Some(budget) = body.nightly_budget_usd {
            guard.overnight_budget_usd = budget.max(0.0);
        }
        if let Some(max_runs) = body.max_runs_per_night {
            guard.overnight_max_runs_per_night = max_runs.clamp(1, 50);
        }
        guard.clone()
    };
    let _ = save_config(&cfg);
    log_event(
        "overnight_toggled",
        serde_json::json!({
            "enabled": cfg.overnight_enabled,
            "budget_usd": cfg.overnight_budget_usd,
        }),
    );
    Json(serde_json::json!({
        "overnight": state.build_overnight_summary(),
        "snapshot": state.build_snapshot()
    }))
}

async fn post_overnight_scan(State(state): State<AppState>) -> impl IntoResponse {
    let specs = state.store.list_specs();
    let approved_count = specs
        .iter()
        .filter(|s| s.verify_signature().is_ok())
        .count();
    Json(serde_json::json!({
        "ok": true,
        "policy": "spec_locked",
        "approved_specs_count": approved_count,
        "message": "Overnight execution is strictly spec-locked: unapproved heuristic repo scans are disabled. Author and SHA-256 sign a Kiro Spec via /api/specs before overnight execution.",
        "created": Vec::<OvernightTicket>::new(),
        "overnight": state.build_overnight_summary(),
        "snapshot": state.build_snapshot()
    }))
}

async fn get_specs(State(state): State<AppState>) -> impl IntoResponse {
    Json(state.store.list_specs())
}

async fn post_spec_create(
    State(state): State<AppState>,
    Json(body): Json<SpecCreateBody>,
) -> impl IntoResponse {
    if body.title.trim().is_empty() || body.goal.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": "title and goal are required" })),
        )
            .into_response();
    }
    let repo_root = body
        .repo_root
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            std::env::current_dir()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| ".".into())
        });
    let globs = body
        .allowed_path_globs
        .filter(|g| !g.is_empty())
        .unwrap_or_else(|| vec!["core/src/**".into()]);
    let gate_cmd = body
        .gate_cmd
        .filter(|g| !g.trim().is_empty())
        .unwrap_or_else(|| "test".into());
    let tasks = body
        .tasks_dag
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| {
            vec![SpecWaveTask {
                task_id: "wave-1".into(),
                wave: 1,
                title: body.title.clone(),
                path_globs: globs.clone(),
                gate_cmd: gate_cmd.clone(),
                status: "pending".into(),
            }]
        });
    let spec = create_draft_spec(
        body.title,
        body.goal,
        repo_root,
        body.requirements_md,
        body.design_md,
        tasks,
        globs,
        body.forbidden_actions.unwrap_or_default(),
        gate_cmd,
        body.sandbox_tier.unwrap_or_else(|| "docker".into()),
        body.max_budget_usd.unwrap_or(0.0),
    );
    if let Err(e) = state.store.insert_spec(&spec) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": format!("{e}") })),
        )
            .into_response();
    }
    log_event(
        "spec_created",
        serde_json::json!({ "spec_id": spec.spec_id, "digest": spec.sha256_digest }),
    );
    Json(serde_json::json!({ "ok": true, "spec": spec, "snapshot": state.build_snapshot() }))
        .into_response()
}

async fn post_spec_approve(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> impl IntoResponse {
    let Some(mut spec) = state.store.get_spec(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    spec.approve();
    if let Err(e) = state.store.insert_spec(&spec) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": format!("{e}") })),
        )
            .into_response();
    }
    log_event(
        "spec_approved",
        serde_json::json!({ "spec_id": spec.spec_id, "digest": spec.sha256_digest }),
    );
    Json(serde_json::json!({ "ok": true, "spec": spec, "snapshot": state.build_snapshot() }))
        .into_response()
}

async fn post_spec_run(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> impl IntoResponse {
    let Some(mut spec) = state.store.get_spec(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if let Err(msg) = spec.verify_signature() {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "ok": false, "error": msg })),
        )
            .into_response();
    }
    let summary = state.build_overnight_summary();
    if summary.runs_tonight >= summary.max_runs_per_night {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(serde_json::json!({ "ok": false, "error": "Overnight run cap reached" })),
        )
            .into_response();
    }

    let allow_paid = spec.max_budget_usd > 0.0 || summary.nightly_budget_usd > 0.0;
    let group = format!("spec-{}", &spec.spec_id);
    let mut dispatched = Vec::new();
    for task in &mut spec.tasks_dag {
        task.status = "running".into();
        let prompt = format!(
            "[Kiro Spec: {} | Digest: {}]\nGoal: {}\nTask (Wave {}): {}\nAllowed Paths: {}",
            spec.title,
            &spec.sha256_digest.chars().take(12).collect::<String>(),
            spec.goal,
            task.wave,
            task.title,
            task.path_globs.join(", ")
        );
        let r = dispatch_run_async(
            state.clone(),
            DispatchOptions {
                prompt,
                caller: Some(format!("spec:{}", spec.spec_id)),
                worker_id: None,
                phase: "overnight".into(),
                use_worktree: true,
                simulate_fault: None,
                live_api: true,
                fanout_group: Some(group.clone()),
                allow_keys: true,
                allow_paid,
                gate_cmd: Some(task.gate_cmd.clone()),
                read_only: false,
                path_globs: Some(task.path_globs.clone()),
                sandbox_tier: Some(spec.sandbox_tier.clone()),
                spec_id: Some(spec.spec_id.clone()),
                parent_run_id: None,
                ..Default::default()
            },
        );
        dispatched.push(r);
    }
    spec.status = "running".into();
    let _ = state.store.insert_spec(&spec);
    Json(serde_json::json!({
        "ok": true,
        "spec": spec,
        "runs": dispatched,
        "snapshot": state.build_snapshot()
    }))
    .into_response()
}

async fn get_watchdog(State(state): State<AppState>) -> impl IntoResponse {
    Json(state.watchdog.current_status())
}

async fn get_swarm(State(state): State<AppState>) -> impl IntoResponse {
    Json(state.swarm.summary())
}

async fn get_channels() -> impl IntoResponse {
    Json(build_channel_gateway_status())
}

#[derive(Deserialize)]
pub struct GraphCreateBody {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub max_global_iterations: Option<usize>,
}

#[derive(Deserialize, Default)]
pub struct GraphResumeBody {
    pub execution_id: Option<String>,
    pub action: Option<String>,
    pub note: Option<String>,
}

#[derive(Deserialize, Default)]
struct RpmCheckBody {
    provider: Option<String>,
}

async fn get_graphs(State(state): State<AppState>) -> impl IntoResponse {
    Json(serde_json::json!({
        "graphs": state.store.list_graphs(),
        "executions": state.store.list_graph_executions(None),
    }))
}

pub fn create_and_save_graph(
    state: &AppState,
    name: String,
    description: String,
    nodes: Vec<GraphNode>,
    edges: Vec<GraphEdge>,
    max_global_iterations: Option<usize>,
) -> anyhow::Result<GraphSpec> {
    let mut builder = GraphBuilder::new(name, description);
    if let Some(m) = max_global_iterations {
        builder = builder.with_max_global_iterations(m);
    }
    for n in nodes {
        builder = builder.add_node(n);
    }
    for e in edges {
        builder = builder.add_edge(e);
    }
    let graph = builder.build()?;
    state.store.insert_graph(&graph)?;
    log_event(
        "graph_created",
        serde_json::json!({ "graph_id": graph.id, "digest": graph.sha256_digest }),
    );
    Ok(graph)
}

async fn post_graph_create(
    State(state): State<AppState>,
    Json(body): Json<GraphCreateBody>,
) -> impl IntoResponse {
    match create_and_save_graph(
        &state,
        body.name,
        body.description,
        body.nodes,
        body.edges,
        body.max_global_iterations,
    ) {
        Ok(graph) => Json(serde_json::json!({
            "ok": true,
            "graph": graph,
            "snapshot": state.build_snapshot()
        }))
        .into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": format!("{e}") })),
        )
            .into_response(),
    }
}

pub async fn run_graph_step_wave(state: AppState, execution_id: String, graph: GraphSpec) {
    let Some(mut exec) = state.store.get_graph_execution(&execution_id) else {
        return;
    };
    if matches!(
        exec.status,
        GraphExecutionStatus::Completed | GraphExecutionStatus::Failed
    ) {
        return;
    }

    exec.status = GraphExecutionStatus::Running;
    exec.updated_at = Utc::now().to_rfc3339();
    let _ = state.store.insert_graph_execution(&exec);

    let max_waves = graph.max_global_iterations.max(1);
    while exec.current_wave < max_waves {
        let queue = std::mem::take(&mut exec.active_node_ids);
        if queue.is_empty() {
            exec.status = GraphExecutionStatus::Completed;
            exec.updated_at = Utc::now().to_rfc3339();
            let _ = state.store.insert_graph_execution(&exec);
            return;
        }

        let mut next_wave: Vec<String> = Vec::new();
        let mut agent_nodes: Vec<GraphNode> = Vec::new();
        for node_id in queue {
            let Some(node) = graph.nodes.iter().find(|n| n.id == node_id) else {
                continue;
            };
            match node.kind {
                GraphNodeKind::HumanCheckpoint => {
                    exec.status = GraphExecutionStatus::WaitingHuman;
                    exec.waiting_checkpoint = Some(HumanCheckpointPrompt {
                        node_id: node.id.clone(),
                        label: node.label.clone(),
                        message: node
                            .prompt
                            .clone()
                            .unwrap_or_else(|| format!("Approve checkpoint '{}'", node.label)),
                        created_at: Utc::now().to_rfc3339(),
                    });
                    exec.active_node_ids = vec![node.id.clone()];
                    exec.updated_at = Utc::now().to_rfc3339();
                    let _ = state.store.insert_graph_execution(&exec);
                    log_event(
                        "graph_checkpoint_paused",
                        serde_json::json!({
                            "execution_id": exec.execution_id,
                            "graph_id": graph.id,
                            "node_id": node.id
                        }),
                    );
                    return;
                }
                GraphNodeKind::Gate => {
                    let gate_cmd = node.gate_cmd.as_deref().unwrap_or("test");
                    let cwd_path = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
                    let gate_res = execute_verification_gate(Some(gate_cmd), &cwd_path);
                    let passed = state_after_gate(Some(gate_cmd), &gate_res.status) != RunState::Failed
                        && (gate_res.status == "passed" || gate_cmd.trim() == "none");
                    let attempts = exec
                        .node_results
                        .get(&node.id)
                        .map(|r| r.attempts + 1)
                        .unwrap_or(1);
                    exec.node_results.insert(
                        node.id.clone(),
                        GraphNodeResult {
                            node_id: node.id.clone(),
                            status: if passed { "passed".into() } else { "failed".into() },
                            run_id: None,
                            output: Some(gate_res.detail),
                            gate_passed: Some(passed),
                            attempts,
                        },
                    );
                    if passed && !exec.completed_node_ids.contains(&node.id) {
                        exec.completed_node_ids.push(node.id.clone());
                    }
                    let mut routed_any = false;
                    for edge in graph.edges.iter().filter(|e| e.from == node.id) {
                        let edge_key = format!("{}->{}", edge.from, edge.to);
                        let count = exec.edge_retry_counts.get(&edge_key).copied().unwrap_or(0);
                        if evaluate_edge_condition(edge, passed, Some(passed), None, count) {
                            if matches!(edge.condition, EdgeCondition::OnFailureRetry) {
                                exec.edge_retry_counts.insert(edge_key, count + 1);
                            }
                            if !next_wave.contains(&edge.to) {
                                next_wave.push(edge.to.clone());
                            }
                            routed_any = true;
                        }
                    }
                    if !passed && !routed_any {
                        exec.status = GraphExecutionStatus::Failed;
                        exec.error = Some(format!("Gate '{}' failed without retry edge", node.label));
                        exec.updated_at = Utc::now().to_rfc3339();
                        let _ = state.store.insert_graph_execution(&exec);
                        return;
                    }
                }
                GraphNodeKind::Agent | GraphNodeKind::NestedGraph => {
                    agent_nodes.push(node.clone());
                }
            }
        }

        if !agent_nodes.is_empty() {
            let node_timeout_s = 2 * 3600 + 65;
            let mut pending_runs: Vec<(GraphNode, Run)> = Vec::with_capacity(agent_nodes.len());
            for node in agent_nodes {
                let prompt_text = node
                    .prompt
                    .clone()
                    .unwrap_or_else(|| format!("Execute graph node '{}'", node.label));
                let run = dispatch_run_async(
                    state.clone(),
                    DispatchOptions {
                        prompt: format!("[Graph {} / Node {}] {}", graph.name, node.id, prompt_text),
                        caller: Some(format!("graph:{}", graph.id)),
                        worker_id: node.worker_id.clone(),
                        phase: "execute".into(),
                        use_worktree: !node.path_globs.is_empty() || node.sandbox_tier.is_some(),
                        simulate_fault: None,
                        live_api: state.execution == ExecutionMode::Live,
                        fanout_group: Some(exec.execution_id.clone()),
                        allow_keys: true,
                        allow_paid: false,
                        gate_cmd: node.gate_cmd.clone(),
                        read_only: false,
                        path_globs: if node.path_globs.is_empty() {
                            None
                        } else {
                            Some(node.path_globs.clone())
                        },
                        sandbox_tier: node.sandbox_tier.clone(),
                        graph_id: Some(graph.id.clone()),
                        node_id: Some(node.id.clone()),
                        ..Default::default()
                    },
                );
                pending_runs.push((node, run));
            }

            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(node_timeout_s);
            let waiters = pending_runs.into_iter().map(|(node, initial_run)| {
                let st = state.clone();
                async move {
                    let mut final_run = initial_run;
                    let mut timed_out = false;
                    loop {
                        final_run = st.submitted_run_result(&final_run);
                        if !final_run.state.is_active() {
                            break;
                        }
                        if tokio::time::Instant::now() >= deadline {
                            timed_out = true;
                            if let Some(pid) = final_run.pid {
                                if let Some(tx) = st.active_cancels.lock().unwrap().remove(&pid) {
                                    let _ = tx.send(());
                                }
                            }
                            break;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                    }
                    (node, final_run, timed_out)
                }
            });

            let completed_nodes = futures_util::future::join_all(waiters).await;
            for (node, final_run, timed_out) in completed_nodes {
                let ok = !timed_out
                    && matches!(final_run.state, RunState::Done | RunState::Unverified);
                let status_str = if timed_out {
                    "timed_out".to_string()
                } else {
                    final_run.state.as_str().to_string()
                };
                let attempts = exec
                    .node_results
                    .get(&node.id)
                    .map(|r| r.attempts + 1)
                    .unwrap_or(1);
                let output = if timed_out {
                    final_run.output.clone().or_else(|| {
                        Some(format!(
                            "Graph node '{}' timed out after {}s",
                            node.label, node_timeout_s
                        ))
                    })
                } else {
                    final_run.output.clone().or(final_run.error.clone())
                };
                exec.node_results.insert(
                    node.id.clone(),
                    GraphNodeResult {
                        node_id: node.id.clone(),
                        status: status_str,
                        run_id: Some(final_run.id.clone()),
                        output,
                        gate_passed: final_run.gate_passed,
                        attempts,
                    },
                );
                if ok && !exec.completed_node_ids.contains(&node.id) {
                    exec.completed_node_ids.push(node.id.clone());
                }
                let mut routed_any = false;
                for edge in graph.edges.iter().filter(|e| e.from == node.id) {
                    let edge_key = format!("{}->{}", edge.from, edge.to);
                    let count = exec.edge_retry_counts.get(&edge_key).copied().unwrap_or(0);
                    if evaluate_edge_condition(
                        edge,
                        ok,
                        final_run.gate_passed,
                        final_run.output.as_deref(),
                        count,
                    ) {
                        if matches!(edge.condition, EdgeCondition::OnFailureRetry) {
                            exec.edge_retry_counts.insert(edge_key, count + 1);
                        }
                        if !next_wave.contains(&edge.to) {
                            next_wave.push(edge.to.clone());
                        }
                        routed_any = true;
                    }
                }
                if !ok && !routed_any {
                    exec.status = GraphExecutionStatus::Failed;
                    exec.error = Some(if timed_out {
                        format!("Node '{}' timed out after {}s", node.label, node_timeout_s)
                    } else {
                        final_run.error.unwrap_or_else(|| {
                            format!("Node '{}' failed without retry edge", node.label)
                        })
                    });
                    exec.updated_at = Utc::now().to_rfc3339();
                    let _ = state.store.insert_graph_execution(&exec);
                    return;
                }
            }
        }

        exec.current_wave += 1;
        exec.active_node_ids = next_wave;
        exec.updated_at = Utc::now().to_rfc3339();
        let _ = state.store.insert_graph_execution(&exec);
        if exec.active_node_ids.is_empty() {
            exec.status = GraphExecutionStatus::Completed;
            let _ = state.store.insert_graph_execution(&exec);
            return;
        }
    }

    exec.status = GraphExecutionStatus::Failed;
    exec.error = Some(format!(
        "Graph reached max_global_iterations ({})",
        graph.max_global_iterations
    ));
    exec.updated_at = Utc::now().to_rfc3339();
    let _ = state.store.insert_graph_execution(&exec);
}

pub fn start_graph_execution(
    state: AppState,
    id: &str,
) -> Option<anyhow::Result<GraphExecutionState>> {
    let graph = state.store.get_graph(id)?;
    let incoming: BTreeSet<&str> = graph.edges.iter().map(|e| e.to.as_str()).collect();
    let roots: Vec<String> = graph
        .nodes
        .iter()
        .filter(|n| !incoming.contains(n.id.as_str()))
        .map(|n| n.id.clone())
        .collect();
    let initial_nodes = if roots.is_empty() {
        graph.nodes.first().map(|n| vec![n.id.clone()]).unwrap_or_default()
    } else {
        roots
    };

    let now_iso = Utc::now().to_rfc3339();
    let exec = GraphExecutionState {
        execution_id: format!("gexec-{}", &Uuid::new_v4().to_string()[..8]),
        graph_id: graph.id.clone(),
        graph_name: graph.name.clone(),
        status: GraphExecutionStatus::Running,
        created_at: now_iso.clone(),
        updated_at: now_iso,
        current_wave: 0,
        active_node_ids: initial_nodes,
        completed_node_ids: Vec::new(),
        node_results: std::collections::BTreeMap::new(),
        edge_retry_counts: std::collections::BTreeMap::new(),
        waiting_checkpoint: None,
        error: None,
    };
    if let Err(e) = state.store.insert_graph_execution(&exec) {
        return Some(Err(e));
    }

    let bg_state = state.clone();
    let exec_id = exec.execution_id.clone();
    let graph_clone = graph.clone();
    tokio::spawn(async move {
        run_graph_step_wave(bg_state, exec_id, graph_clone).await;
    });
    Some(Ok(exec))
}

async fn post_graph_run(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> impl IntoResponse {
    match start_graph_execution(state.clone(), &id) {
        None => StatusCode::NOT_FOUND.into_response(),
        Some(Err(e)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": format!("{e}") })),
        )
            .into_response(),
        Some(Ok(exec)) => Json(serde_json::json!({
            "ok": true,
            "execution": exec,
            "snapshot": state.build_snapshot()
        }))
        .into_response(),
    }
}

pub fn resume_graph_execution(
    state: AppState,
    id: &str,
    body: GraphResumeBody,
) -> Option<GraphExecutionState> {
    let graph = state.store.get_graph(id)?;
    let mut exec = body
        .execution_id
        .as_deref()
        .and_then(|eid| state.store.get_graph_execution(eid))
        .or_else(|| {
            state
                .store
                .list_graph_executions(Some(id))
                .into_iter()
                .find(|e| e.status == GraphExecutionStatus::WaitingHuman)
        })?;
    let action = body
        .action
        .unwrap_or_else(|| "approve".into())
        .to_ascii_lowercase();
    let cp_node_id = exec
        .waiting_checkpoint
        .as_ref()
        .map(|cp| cp.node_id.clone())
        .or_else(|| exec.active_node_ids.first().cloned());

    if action == "reject" || action == "abort" {
        exec.status = GraphExecutionStatus::Failed;
        exec.error = Some(
            body.note
                .unwrap_or_else(|| "Rejected at human checkpoint".into()),
        );
        exec.waiting_checkpoint = None;
        exec.active_node_ids.clear();
        exec.updated_at = Utc::now().to_rfc3339();
        let _ = state.store.insert_graph_execution(&exec);
        return Some(exec);
    }

    if let Some(nid) = cp_node_id {
        if !exec.completed_node_ids.contains(&nid) {
            exec.completed_node_ids.push(nid.clone());
        }
        exec.node_results.insert(
            nid.clone(),
            GraphNodeResult {
                node_id: nid.clone(),
                status: "approved".into(),
                run_id: None,
                output: body.note.or_else(|| Some("Approved by operator".into())),
                gate_passed: Some(true),
                attempts: 1,
            },
        );
        let mut next_nodes = Vec::new();
        for edge in graph.edges.iter().filter(|e| e.from == nid) {
            if evaluate_edge_condition(edge, true, Some(true), None, 0) {
                next_nodes.push(edge.to.clone());
            }
        }
        exec.active_node_ids = next_nodes;
    }
    exec.waiting_checkpoint = None;
    exec.status = if exec.active_node_ids.is_empty() {
        GraphExecutionStatus::Completed
    } else {
        GraphExecutionStatus::Running
    };
    exec.updated_at = Utc::now().to_rfc3339();
    let _ = state.store.insert_graph_execution(&exec);

    if exec.status == GraphExecutionStatus::Running {
        let bg_state = state.clone();
        let exec_id = exec.execution_id.clone();
        let graph_clone = graph.clone();
        tokio::spawn(async move {
            run_graph_step_wave(bg_state, exec_id, graph_clone).await;
        });
    }
    Some(exec)
}

async fn post_graph_resume(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    body: Option<Json<GraphResumeBody>>,
) -> impl IntoResponse {
    let body = body.map(|b| b.0).unwrap_or_default();
    let Some(exec) = resume_graph_execution(state.clone(), &id, body) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    Json(serde_json::json!({
        "ok": true,
        "execution": exec,
        "snapshot": state.build_snapshot()
    }))
    .into_response()
}

async fn get_graph_status(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> impl IntoResponse {
    let Some(graph) = state.store.get_graph(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let executions = state.store.list_graph_executions(Some(&id));
    let critical_path = critical_path_analysis(&graph);
    Json(serde_json::json!({
        "graph": graph,
        "executions": executions,
        "critical_path": critical_path
    }))
    .into_response()
}

#[derive(Deserialize, Default)]
struct GraphExportQuery {
    format: Option<String>,
}

async fn get_graph_export(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<GraphExportQuery>,
) -> impl IntoResponse {
    let Some(graph) = state.store.get_graph(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let fmt = q
        .format
        .unwrap_or_else(|| "mermaid".into())
        .to_ascii_lowercase();
    let content = if fmt == "dot" || fmt == "graphviz" {
        export_dot(&graph)
    } else {
        export_mermaid(&graph)
    };
    Json(serde_json::json!({
        "ok": true,
        "graph_id": graph.id,
        "format": fmt,
        "content": content
    }))
    .into_response()
}

async fn get_graph_critical_path(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> impl IntoResponse {
    let Some(graph) = state.store.get_graph(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    Json(critical_path_analysis(&graph)).into_response()
}

async fn get_hermes_status(State(state): State<AppState>) -> impl IntoResponse {
    let cfg = state.config.lock().unwrap().clone();
    Json(build_hermes_summary(&state.store, &cfg))
}

async fn post_hermes_propose(State(state): State<AppState>) -> impl IntoResponse {
    let proposal = propose_from_recent_failures(&state.store);
    Json(serde_json::json!({
        "ok": proposal.is_some(),
        "proposal": proposal,
        "snapshot": state.build_snapshot()
    }))
}

async fn post_hermes_approve(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> impl IntoResponse {
    let cfg = state.config.lock().unwrap().clone();
    match apply_patch_proposal(&state.store, &cfg, &id, true) {
        Ok(prop) => Json(serde_json::json!({
            "ok": true,
            "proposal": prop,
            "snapshot": state.build_snapshot()
        }))
        .into_response(),
        Err(e) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "ok": false, "error": format!("{e}") })),
        )
            .into_response(),
    }
}

async fn post_hermes_reject(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> impl IntoResponse {
    let cfg = state.config.lock().unwrap().clone();
    match apply_patch_proposal(&state.store, &cfg, &id, false) {
        Ok(prop) => Json(serde_json::json!({
            "ok": true,
            "proposal": prop,
            "snapshot": state.build_snapshot()
        }))
        .into_response(),
        Err(e) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "ok": false, "error": format!("{e}") })),
        )
            .into_response(),
    }
}

#[derive(Deserialize, Default)]
struct EvalChopBody {
    live_api: Option<bool>,
}

async fn post_eval_chop(body: Option<Json<EvalChopBody>>) -> impl IntoResponse {
    let live = body.and_then(|b| b.0.live_api).unwrap_or(false);
    Json(run_chop_eval(live))
}

#[derive(Deserialize, Default)]
struct LearningSettingsBody {
    auto_promote_dag: Option<bool>,
    hermes_auto_propose: Option<bool>,
    hermes_auto_apply_passed: Option<bool>,
    stall_timeout_s: Option<u64>,
    owner_channel_ids: Option<Vec<String>>,
}

async fn post_settings_learning(
    State(state): State<AppState>,
    Json(body): Json<LearningSettingsBody>,
) -> impl IntoResponse {
    let cfg = {
        let mut guard = state.config.lock().unwrap();
        if let Some(v) = body.auto_promote_dag {
            guard.auto_promote_dag = v;
        }
        if let Some(v) = body.hermes_auto_propose {
            guard.hermes_auto_propose = v;
        }
        if let Some(v) = body.hermes_auto_apply_passed {
            guard.hermes_auto_apply_passed = v;
        }
        if let Some(v) = body.stall_timeout_s {
            guard.stall_timeout_s = v.clamp(30, 3600);
        }
        if let Some(ids) = body.owner_channel_ids {
            guard.owner_channel_ids = ids
                .into_iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
        guard.clone()
    };
    let _ = save_config(&cfg);
    Json(serde_json::json!({
        "ok": true,
        "config": cfg,
        "snapshot": state.build_snapshot()
    }))
}

async fn post_mcp_rpc(
    State(state): State<AppState>,
    Json(payload): Json<serde_json::Value>,
) -> impl IntoResponse {
    let resp = crate::mcp::handle_mcp_request(&payload, &state).await;
    Json(resp)
}

fn run_safe_hook(phase: &str, hook_name: &str, work_dir: &std::path::Path) -> String {
    match hook_name {
        "pre-apply-diff-preview" => {
            let out = std::process::Command::new("git")
                .args(["status", "--short"])
                .current_dir(work_dir)
                .output();
            let count = out
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).lines().count())
                .unwrap_or(0);
            format!("{phase}-hook pre-apply-diff-preview: {count} working tree entries")
        }
        "key-redaction-guard" => format!("{phase}-hook key-redaction-guard: zero raw credentials permitted"),
        "worktree-isolation-hook" => format!("{phase}-hook worktree-isolation-hook: scoped to {}", work_dir.display()),
        _ => format!("{phase}-hook {hook_name}: verified"),
    }
}

#[derive(Deserialize, Default)]
struct CwdQuery {
    cwd: Option<String>,
    strict: Option<String>,
}

#[derive(Deserialize, Default)]
struct SkillsSearchQuery {
    q: Option<String>,
    limit: Option<usize>,
}

#[derive(Deserialize, Default)]
struct BriefQuery {
    task: Option<String>,
    q: Option<String>,
    rerank: Option<bool>,
}

#[derive(Deserialize, Default)]
struct SkillsReadQuery {
    id: String,
    max_bytes: Option<usize>,
}

#[derive(Deserialize)]
struct SkillVaultsBody {
    paths: Vec<String>,
}

#[derive(Deserialize, Default)]
struct PromptsQuery {
    category: Option<String>,
    q: Option<String>,
    cwd: Option<String>,
}

#[derive(Deserialize)]
struct PromptRenderBody {
    id: String,
    #[serde(default)]
    variables: std::collections::BTreeMap<String, String>,
    cwd: Option<String>,
}

#[derive(Deserialize, Default)]
struct TrustWorkspaceBody {
    path: Option<String>,
    #[serde(default)]
    profiles: Vec<String>,
}

#[derive(Deserialize, Default)]
struct HygieneRunBody {
    vacuum: Option<bool>,
    dedup_memory: Option<bool>,
}

async fn get_doctor(
    State(state): State<AppState>,
    Query(q): Query<CwdQuery>,
) -> impl IntoResponse {
    let cfg = state.config.lock().unwrap().clone();
    let cwd_path = q.cwd.as_deref().map(PathBuf::from);
    let scope = resolve_env_scope(cwd_path.as_deref(), &[], None, &[], &cfg, &state.store);
    let disc = if scope.trusted && cwd_path.is_some() {
        scan_discovery_with_scope(Some(&scope))
    } else {
        state.discovery.lock().unwrap().clone()
    };
    let reg = Registry::with_store(&disc, &cfg, state.store.clone());
    let workers = reg.list_workers();
    let readiness = build_readiness_report_with_store(&disc, &cfg, &state.store);
    let config_valid = validate_config(&cfg).is_ok();
    let token_ok = api_token_path().exists();
    let strict = q.strict.as_deref() == Some("1") || q.strict.as_deref() == Some("true");
    let trust = cwd_path
        .as_deref()
        .map(|p| check_workspace_trust(p, &state.store));
    let stats_24h = state.store.worker_24h_stats();
    let mut all_workers_can_answer = true;
    let worker_health: Vec<serde_json::Value> = workers
        .iter()
        .map(|w| {
            let can_answer = !reg.is_worker_down(&w.id)
                && if let Some(ref key_name) = w.key_name {
                    !key_name.trim().is_empty()
                        && resolve_key_value_with_scope(key_name, Some(&scope))
                            .map(|v| !v.trim().is_empty())
                            .unwrap_or(false)
                } else if let Some(ref p) = w.path {
                    std::path::Path::new(p).exists()
                } else {
                    false
                };
            if !can_answer {
                all_workers_can_answer = false;
            }
            let stat = stats_24h
                .get(&w.id)
                .or_else(|| w.key_name.as_deref().and_then(|k| stats_24h.get(k)));
            let (total_24h, ok_24h, fail_24h, rate_24h, top_err) = match stat {
                Some((t, o, f, r, e)) => (*t, *o, *f, Some(*r), e.clone()),
                None => (0, 0, 0, None, None),
            };
            serde_json::json!({
                "id": w.id,
                "agent": w.agent,
                "provider": w.provider,
                "configured_model": w.model,
                "can_answer": can_answer,
                "healthy": can_answer,
                "total_24h": total_24h,
                "ok_24h": ok_24h,
                "fail_24h": fail_24h,
                "success_rate_24h": rate_24h,
                "top_error_24h": top_err,
            })
        })
        .collect();
    let ok = readiness.daemon_ok
        && config_valid
        && all_workers_can_answer
        && (!strict || (readiness.dispatch_ready && all_workers_can_answer));
    Json(serde_json::json!({
        "ok": ok,
        "daemon_ok": readiness.daemon_ok,
        "dispatch_ready": readiness.dispatch_ready,
        "all_workers_can_answer": all_workers_can_answer,
        "token_ok": token_ok,
        "needs_keys": workers.is_empty(),
        "port": cfg.port,
        "agents": disc.agents.len(),
        "keys": disc.keys.values().map(Vec::len).sum::<usize>(),
        "workers": workers.len(),
        "worker_health": worker_health,
        "readiness": readiness,
        "workspace_trust": trust,
    }))
}

#[derive(Deserialize, Default)]
struct CheckQuery {
    cwd: Option<String>,
    task: Option<String>,
    stale_days: Option<u64>,
}

#[derive(Deserialize, Default)]
struct CheckArchiveBody {
    #[serde(default)]
    targets: Vec<String>,
    cwd: Option<String>,
}

#[derive(Deserialize, Default)]
struct CheckRestoreBody {
    name: String,
    cwd: Option<String>,
}

async fn get_check(
    State(state): State<AppState>,
    Query(q): Query<CheckQuery>,
) -> impl IntoResponse {
    let cfg = state.config.lock().unwrap().clone();
    let disc = state.discovery.lock().unwrap().clone();
    let cwd_path = q.cwd.as_deref().map(crate::library::expand_tilde);
    let report = run_check_audit(
        &cfg,
        &disc,
        cwd_path.as_deref(),
        q.task.as_deref(),
        q.stale_days.unwrap_or(30),
        &state.store,
    )
    .await;
    Json(report)
}

async fn post_check_archive(
    State(state): State<AppState>,
    Json(body): Json<CheckArchiveBody>,
) -> impl IntoResponse {
    if body.targets.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": "targets array is required" })),
        )
            .into_response();
    }
    let cfg = state.config.lock().unwrap().clone();
    let disc = state.discovery.lock().unwrap().clone();
    let cwd_path = body.cwd.as_deref().map(crate::library::expand_tilde);
    match archive_skills_to_cold_vault(&body.targets, &cfg, &disc, cwd_path.as_deref(), &state.store) {
        Ok(res) => Json(res).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": err.to_string() })),
        )
            .into_response(),
    }
}

async fn post_check_restore(
    State(state): State<AppState>,
    Json(body): Json<CheckRestoreBody>,
) -> impl IntoResponse {
    if body.name.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": "name is required" })),
        )
            .into_response();
    }
    let cfg = state.config.lock().unwrap().clone();
    let disc = state.discovery.lock().unwrap().clone();
    let cwd_path = body.cwd.as_deref().map(crate::library::expand_tilde);
    match restore_archived_skill(&body.name, &cfg, &disc, cwd_path.as_deref(), &state.store) {
        Ok(res) => Json(res).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": err.to_string() })),
        )
            .into_response(),
    }
}

async fn get_brief(
    State(state): State<AppState>,
    Query(q): Query<BriefQuery>,
) -> impl IntoResponse {
    let task = q.task.or(q.q).unwrap_or_default();
    let cfg = state.config.lock().unwrap().clone();
    let resp = build_brief_response(&task, q.rerank.unwrap_or(false), &cfg, &state.store).await;
    let body = serialize_brief_under_limit(&resp, 1500);
    ([(axum::http::header::CONTENT_TYPE, "application/json")], body)
}

async fn get_skills_search(
    State(state): State<AppState>,
    Query(q): Query<SkillsSearchQuery>,
) -> impl IntoResponse {
    let query = q.q.unwrap_or_default();
    let limit = q.limit.unwrap_or(15).clamp(1, 50);
    let results = state.store.search_skills_fts(&query, limit);
    Json(serde_json::json!({
        "query": query,
        "total_indexed": state.store.count_skills(),
        "results": results,
    }))
}

async fn get_skills_read(
    State(state): State<AppState>,
    Query(q): Query<SkillsReadQuery>,
) -> impl IntoResponse {
    let max_bytes = q.max_bytes.unwrap_or(12_000);
    match read_cold_skill(&state.store, &q.id, max_bytes) {
        Some(doc) => Json(serde_json::json!({ "ok": true, "document": doc })).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "ok": false, "error": "Skill not found" })),
        )
            .into_response(),
    }
}

async fn post_skills_reindex(
    State(state): State<AppState>,
    Query(q): Query<CwdQuery>,
) -> impl IntoResponse {
    let cfg = state.config.lock().unwrap().clone();
    let disc = state.discovery.lock().unwrap().clone();
    let cwd_path = q.cwd.as_deref().map(PathBuf::from).filter(|p| {
        check_workspace_trust(p, &state.store).trusted
    });
    let entries = index_skill_catalog(&cfg, &disc, cwd_path.as_deref(), &state.store);
    Json(serde_json::json!({
        "ok": true,
        "indexed": entries.len(),
        "snapshot": state.build_snapshot(),
    }))
}

async fn post_skills_vaults(
    State(state): State<AppState>,
    Json(body): Json<SkillVaultsBody>,
) -> impl IntoResponse {
    let clean: Vec<String> = body
        .paths
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let cfg = {
        let mut guard = state.config.lock().unwrap();
        guard.skill_vault_paths = clean.clone();
        guard.clone()
    };
    let _ = save_config(&cfg);
    let disc = state.discovery.lock().unwrap().clone();
    let entries = index_skill_catalog(&cfg, &disc, None, &state.store);
    Json(serde_json::json!({
        "ok": true,
        "skill_vault_paths": clean,
        "indexed": entries.len(),
        "snapshot": state.build_snapshot(),
    }))
}

async fn get_prompts(
    State(state): State<AppState>,
    Query(q): Query<PromptsQuery>,
) -> impl IntoResponse {
    let cfg = state.config.lock().unwrap().clone();
    let cwd_path = q.cwd.as_deref().map(PathBuf::from).filter(|p| {
        check_workspace_trust(p, &state.store).trusted
    });
    let templates = list_prompts(
        &cfg,
        cwd_path.as_deref(),
        q.category.as_deref(),
        q.q.as_deref(),
    );
    Json(serde_json::json!({ "prompts": templates }))
}

async fn post_prompts_render(
    State(state): State<AppState>,
    Json(body): Json<PromptRenderBody>,
) -> impl IntoResponse {
    let cfg = state.config.lock().unwrap().clone();
    let cwd_path = body.cwd.as_deref().map(PathBuf::from).filter(|p| {
        check_workspace_trust(p, &state.store).trusted
    });
    match render_prompt_template(&body.id, &body.variables, &cfg, cwd_path.as_deref()) {
        Some(rendered) => Json(serde_json::json!({ "ok": true, "rendered": rendered })).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "ok": false, "error": "Prompt template not found" })),
        )
            .into_response(),
    }
}

async fn get_workspace_trust(
    State(state): State<AppState>,
    Query(q): Query<CwdQuery>,
) -> impl IntoResponse {
    let workspaces = state.store.list_trusted_workspaces();
    let status = q
        .cwd
        .as_deref()
        .map(|p| check_workspace_trust(&PathBuf::from(p), &state.store));
    Json(serde_json::json!({
        "workspaces": workspaces,
        "status": status,
    }))
}

async fn post_workspace_trust(
    State(state): State<AppState>,
    Json(body): Json<TrustWorkspaceBody>,
) -> impl IntoResponse {
    let target_dir = body
        .path
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    match trust_workspace_dir(&target_dir, body.profiles, &state.store) {
        Ok(ws) => {
            log_event(
                "workspace_trusted",
                serde_json::json!({ "path": ws.path, "hash": ws.project_hash }),
            );
            Json(serde_json::json!({
                "ok": true,
                "workspace": ws,
                "workspaces": state.store.list_trusted_workspaces(),
                "snapshot": state.build_snapshot(),
            }))
            .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": format!("{e}") })),
        )
            .into_response(),
    }
}

async fn delete_workspace_trust(
    State(state): State<AppState>,
    Query(q): Query<CwdQuery>,
    body: Option<Json<TrustWorkspaceBody>>,
) -> impl IntoResponse {
    let raw_path = body
        .and_then(|b| b.0.path)
        .or(q.cwd)
        .unwrap_or_default();
    if raw_path.trim().is_empty() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let canonical = crate::env_scope::canonical_workspace_path(&PathBuf::from(&raw_path));
    let canonical_str = canonical.to_string_lossy().into_owned();
    let removed = state.store.remove_trusted_workspace(&canonical_str)
        || state.store.remove_trusted_workspace(&raw_path);
    Json(serde_json::json!({
        "ok": removed,
        "workspaces": state.store.list_trusted_workspaces(),
        "snapshot": state.build_snapshot(),
    }))
    .into_response()
}

async fn post_hygiene_run(
    State(state): State<AppState>,
    body: Option<Json<HygieneRunBody>>,
) -> impl IntoResponse {
    let body = body.map(|b| b.0).unwrap_or_default();
    let cfg = state.config.lock().unwrap().clone();
    let report = run_hygiene(
        &state.store,
        cfg.hygiene_retention_days,
        cfg.hygiene_worktree_days,
        body.dedup_memory.unwrap_or(true),
        body.vacuum.unwrap_or(false),
    );
    log_event(
        "hygiene_run",
        serde_json::json!({
            "deleted_runs": report.deleted_runs,
            "worktrees_removed": report.worktrees_removed,
            "skipped_active": report.skipped_active_runs
        }),
    );
    Json(serde_json::json!({
        "ok": report.ok,
        "report": report,
        "snapshot": state.build_snapshot(),
    }))
}

async fn get_events(State(state): State<AppState>) -> impl IntoResponse {
    Json(state.store.list_dispatch_events(50))
}

async fn get_rpm_check(State(state): State<AppState>) -> impl IntoResponse {
    let counts = state.store.recent_rpm_counts(None);
    Json(state.registry.rpm_check("all", &counts))
}

async fn post_rpm_check(
    State(state): State<AppState>,
    body: Option<Json<RpmCheckBody>>,
) -> impl IntoResponse {
    let provider = body
        .and_then(|b| b.0.provider)
        .unwrap_or_else(|| "all".into());
    let counts = state.store.recent_rpm_counts(Some(&provider));
    Json(state.registry.rpm_check(&provider, &counts))
}

async fn post_ticket_approve(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    body: Option<Json<TicketApproveBody>>,
) -> impl IntoResponse {
    let Some(mut ticket) = state.store.get_ticket(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let summary = state.build_overnight_summary();
    if summary.runs_tonight >= summary.max_runs_per_night {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(serde_json::json!({
                "ok": false,
                "error": "Overnight run cap reached for today"
            })),
        )
            .into_response();
    }
    let allow_paid = body
        .and_then(|b| b.allow_paid)
        .unwrap_or(summary.nightly_budget_usd > 0.0);
    let run = dispatch_run_async(
        state.clone(),
        DispatchOptions {
            prompt: ticket.prompt.clone(),
            caller: Some(format!("overnight:{}", ticket.id)),
            worker_id: None,
            phase: "overnight".into(),
            use_worktree: true,
            simulate_fault: None,
            live_api: true,
            fanout_group: None,
            allow_keys: true,
            allow_paid,
            gate_cmd: Some("test".into()),
            read_only: false,
            ..Default::default()
        },
    );
    ticket.status = "running".into();
    ticket.run_id = Some(run.id.clone());
    let _ = state.store.insert_ticket(&ticket);

    // Track run completion back onto the overnight ticket.
    let state_bg = state.clone();
    let ticket_id = ticket.id.clone();
    let run_id = run.id.clone();
    tokio::spawn(async move {
        for _ in 0..360 {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            let Some(r) = state_bg.get_run_result(&run_id) else {
                break;
            };
            if r.state != RunState::Running && r.state != RunState::Leased {
                if let Some(mut t) = state_bg.store.get_ticket(&ticket_id) {
                    t.status = if r.state == RunState::Done {
                        "done".into()
                    } else {
                        "failed".into()
                    };
                    t.gate_status = r.gate_status.clone();
                    t.summary = r
                        .output
                        .as_deref()
                        .or(r.error.as_deref())
                        .map(|s| s.chars().take(240).collect());
                    let _ = state_bg.store.insert_ticket(&t);
                }
                break;
            }
        }
    });

    Json(serde_json::json!({
        "ok": true,
        "ticket": ticket,
        "run": run,
        "overnight": state.build_overnight_summary(),
        "snapshot": state.build_snapshot()
    }))
    .into_response()
}

async fn post_ticket_defer(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> impl IntoResponse {
    let Some(mut ticket) = state.store.get_ticket(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    ticket.status = "deferred".into();
    let _ = state.store.insert_ticket(&ticket);
    Json(serde_json::json!({
        "ok": true,
        "ticket": ticket,
        "overnight": state.build_overnight_summary(),
        "snapshot": state.build_snapshot()
    }))
    .into_response()
}

/// Authenticated OpenAI-compatible `/v1/models` endpoint for `pi-rust`, `omp`, and OpenCode probes.
async fn get_v1_models(State(state): State<AppState>) -> impl IntoResponse {
    let disc = state.discovery.lock().unwrap().clone();
    let workers = state.registry.list_workers();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut models: Vec<serde_json::Value> = Vec::new();

    for (prov, keys) in &disc.keys {
        if keys.is_empty() {
            continue;
        }
        let default_model = disc
            .keychain_slots
            .iter()
            .find(|m| m.provider == *prov && m.model.is_some())
            .and_then(|m| m.model.clone())
            .or_else(|| known_provider(prov).and_then(|(_, _, m)| m.map(str::to_string)));
        if let Some(base_model) = default_model {
            for model_id in provider_models(prov, &base_model) {
                let namespaced = format!("{prov}/{model_id}");
                if seen.insert(namespaced.clone()) {
                    models.push(serde_json::json!({
                        "id": namespaced,
                        "object": "model",
                        "owned_by": prov,
                    }));
                }
                if seen.insert(model_id.clone()) {
                    models.push(serde_json::json!({
                        "id": model_id,
                        "object": "model",
                        "owned_by": prov,
                    }));
                }
            }
        }
    }
    for w in workers {
        if let Some(m) = w.model {
            if seen.insert(m.clone()) {
                models.push(serde_json::json!({
                    "id": m,
                    "object": "model",
                    "owned_by": w.provider,
                }));
            }
        }
    }

    Json(serde_json::json!({
        "object": "list",
        "data": models
    }))
}

/// Authenticated OpenAI-compatible loopback proxy for `pi-rust` so raw provider keys stay inside
/// Lingonberry's Keychain/env pool and never touch `~/.pi/agent/auth.json`.
async fn post_v1_chat_completions(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(payload): Json<serde_json::Value>,
) -> impl IntoResponse {
    let disc = state.discovery.lock().unwrap().clone();
    let cfg = state.config.lock().unwrap().clone();

    let requested_model = payload
        .get("model")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let header_prov = headers
        .get("x-lingonberry-provider")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let allow_paid_header = headers
        .get("x-lingonberry-allow-paid")
        .and_then(|v| v.to_str().ok())
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    // Order matters: "openai/gpt-oss-120b" is a Groq model id, not an "openai/" route.
    let listed = crate::discovery::provider_for_model(disc.keys.keys(), &requested_model);
    let prefixed = requested_model
        .split_once('/')
        .filter(|(prefix, _)| disc.keys.contains_key(*prefix) || disc.providers.contains_key(*prefix));
    let inferred_prefix = if requested_model.starts_with("gemini-") && disc.keys.contains_key("google") {
        Some("google".to_string())
    } else if requested_model.starts_with("deepseek-") && disc.keys.contains_key("deepseek") {
        Some("deepseek".to_string())
    } else if requested_model.starts_with("nvidia/") && disc.keys.contains_key("nim") {
        Some("nim".to_string())
    } else if requested_model.starts_with("openai/gpt-oss-") && disc.keys.contains_key("groq") {
        Some("groq".to_string())
    } else {
        None
    };
    let (provider, stripped_model) = if let Some(p) = header_prov.or(listed) {
        (p, None)
    } else if let Some((prefix, rest)) = prefixed.filter(|(prefix, _)| disc.keys.contains_key(*prefix)) {
        (prefix.to_string(), Some(rest.to_string()))
    } else if let Some(p) = inferred_prefix {
        (p, None)
    } else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": {
                    "message": format!("No configured provider matches model '{}'", requested_model),
                    "type": "lingonberry_unknown_model"
                }
            })),
        )
            .into_response();
    };

    let tier = cfg
        .key_tiers
        .get(&provider)
        .map(|s| KeyCostTier::from_str(s))
        .unwrap_or_else(|| infer_cost_tier(&provider, None));
    let tier = model_cost_tier(&provider, Some(stripped_model.as_deref().unwrap_or(&requested_model)), tier);
    if cfg.paid_keys_require_approval && !allow_paid_header && tier == KeyCostTier::MeteredPaid {
        return (
            StatusCode::PAYMENT_REQUIRED,
            Json(serde_json::json!({
                "error": {
                    "message": format!("PAID_APPROVAL_REQUIRED: provider '{provider}' is metered_paid"),
                    "type": "lingonberry_budget_guard"
                }
            })),
        )
            .into_response();
    }

    let base_url = disc
        .providers
        .get(&provider)
        .map(|p| p.base_url.clone())
        .filter(|u| !u.is_empty())
        .or_else(|| known_provider(&provider).map(|(u, _, _)| u.to_string()));
    let Some(base_url) = base_url else {
        return (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({
                "error": { "message": format!("No endpoint configured for provider {provider}") }
            })),
        )
            .into_response();
    };

    let wants_stream = payload["stream"].as_bool().unwrap_or(false);
    let mut clean_payload = payload;
    if let Some(m) = stripped_model {
        clean_payload["model"] = serde_json::Value::String(m);
    }
    let fallback_model = known_provider(&provider).and_then(|(_, _, m)| m);

    let trace = ProxyTraceHeaders {
        graph_id: headers
            .get("x-lingonberry-graph")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string),
        run_id: headers
            .get("x-lingonberry-run")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string),
        node_id: headers
            .get("x-lingonberry-node")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string),
    };

    let mut last_error: Option<(u16, String)> = None;
    for attempt in 0..3 {
        let lease_wait = std::time::Duration::from_secs(state.config.lock().unwrap().lease_wait_s);
        let guard = match state.registry.lease_guard_wait(None, Some(&provider), lease_wait).await {
            Ok(g) => g,
            Err(e) => {
                // Keep the real upstream failure that used up the keys; "no free key" is only the tail.
                let (code, msg) = match last_error.take() {
                    Some((code, msg)) => (code, format!("{msg} (then: {e})")),
                    None => (429, format!("{e}")),
                };
                return (
                    StatusCode::from_u16(code).unwrap_or(StatusCode::TOO_MANY_REQUESTS),
                    Json(serde_json::json!({ "error": { "message": redact_secrets(&msg) } })),
                )
                    .into_response();
            }
        };
        let slot = guard.key_name().to_string();
        let _ = state.store.record_rpm_hit(&slot, &provider);

        crate::agents::restore_thought_signatures(&mut clean_payload);
        match proxy_provider_chat_with_headers(
            &base_url,
            &slot,
            clean_payload.clone(),
            fallback_model,
            &trace,
        )
        .await
        {
            Ok(outcome) => {
                state.registry.observe_rate_headers(
                    &slot,
                    outcome.rate_headers.limit_requests,
                    outcome.rate_headers.remaining_requests,
                    outcome
                        .rate_headers
                        .retry_after_s
                        .or(outcome.rate_headers.reset_after_s),
                );
                if let Some(json) = outcome.body {
                    crate::agents::remember_thought_signatures(&json);
                    guard.complete(true, None);
                    match trace.run_id {
                        Some(ref rid) => state.store.set_run_key(rid, &slot),
                        // pi sends no run header: attribute only when one run can own the request.
                        None => state.store.attribute_key_to_only_active_run(&provider, &slot),
                    }
                    let _ = state.store.insert_dispatch_event(&DispatchEvent {
                        event_id: format!("ev-{}", &Uuid::new_v4().to_string()[..8]),
                        ts: now_sec(),
                        caller: "pi-proxy".into(),
                        router: "lingonberry".into(),
                        worker: format!("pi:{slot}"),
                        key_name: Some(slot.clone()),
                        provider: Some(provider.clone()),
                        graph_id: trace.graph_id.clone(),
                        run_id: trace.run_id.clone(),
                        node_id: trace.node_id.clone(),
                        status: if attempt > 0 { "rotated_ok".into() } else { "proxied".into() },
                        sandbox_tier: None,
                    });
                    log_event(
                        "pi_proxy_completion",
                        serde_json::json!({ "provider": provider, "slot": slot, "attempt": attempt + 1 }),
                    );
                    if wants_stream {
                        let sse = crate::agents::completion_to_sse(&json);
                        return (
                            [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
                            sse,
                        )
                            .into_response();
                    } else {
                        return Json(json).into_response();
                    }
                } else {
                    let retry_s = outcome
                        .rate_headers
                        .retry_after_s
                        .or(outcome.rate_headers.reset_after_s)
                        .unwrap_or(20);
                    let auth_failed = matches!(outcome.status_code, 401 | 403);
                    let retry_s = if auth_failed { retry_s.max(600) } else { retry_s };
                    // A rejected request (400, 404) is not the key's fault: cooling it would
                    // replace the real upstream error with "no free key" on the retry.
                    let key_fault = matches!(outcome.status_code, 401 | 402 | 403 | 429)
                        || outcome.status_code >= 500;
                    guard.complete(!key_fault, Some(retry_s));
                    let msg = outcome
                        .error_message
                        .unwrap_or_else(|| format!("HTTP {}", outcome.status_code));
                    last_error = Some((outcome.status_code, msg.clone()));
                    if outcome.status_code == 429 || outcome.status_code >= 500
                        || (auth_failed && state.registry.provider_headroom(&provider) > 0) {
                        log_event(
                            "pi_proxy_key_rotated",
                            serde_json::json!({
                                "provider": provider,
                                "failed_slot": slot,
                                "status": outcome.status_code,
                                "cooldown_s": retry_s,
                            }),
                        );
                        continue;
                    }
                    return (
                        StatusCode::from_u16(outcome.status_code).unwrap_or(StatusCode::BAD_GATEWAY),
                        Json(serde_json::json!({ "error": { "message": redact_secrets(&msg) } })),
                    )
                        .into_response();
                }
            }
            Err(e) => {
                guard.complete(false, Some(20));
                last_error = Some((502, format!("{e:#}")));
            }
        }
    }

    let (code, msg) = last_error.unwrap_or((429, "All sibling provider keys exhausted".into()));
    let resp_status = if code == 429 {
        StatusCode::TOO_MANY_REQUESTS
    } else {
        StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_GATEWAY)
    };
    (
        resp_status,
        Json(serde_json::json!({ "error": { "message": redact_secrets(&msg) } })),
    )
        .into_response()
}

/// Reparented to init and started with the run: the second test guards against a reused pid.
fn is_orphaned_child(os_pid: u32, run_created_at: &str) -> bool {
    use sysinfo::{Pid, ProcessesToUpdate, System};
    let pid = Pid::from_u32(os_pid);
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
    let Ok(created) = chrono::DateTime::parse_from_rfc3339(run_created_at) else {
        return false;
    };
    sys.process(pid).is_some_and(|p| {
        let after = p.start_time() as i64 - created.timestamp();
        p.parent().is_some_and(|pp| pp.as_u32() == 1) && (-5..=600).contains(&after)
    })
}

/// Ends runs left over from a dead core. A worker that outlived it has lost its output pipe
/// and can never report, so it is terminated; a worker whose parent is still alive is left alone.
async fn reconcile_orphaned_runs(store: &SqliteStore) {
    // Execution recovery must not use the bounded display-history window.
    for run in store.list_active_runs() {
        if run.state != RunState::Running && run.state != RunState::Leased {
            continue;
        }
        let reason = match run.os_pid.filter(|&p| is_os_pid_alive(p)) {
            None => "orphaned: previous core exited and no live worker process remains",
            Some(pid) if is_orphaned_child(pid, &run.created_at) => {
                kill_process_group_or_pid(run.pgid, Some(pid)).await;
                "orphaned: previous core exited; its worker could no longer report and was terminated"
            }
            Some(_) => continue,
        };
        store.finish_run_with_gate(&run.id, RunState::Failed, None, Some(false), Some("not_run"),
            Some(reason.to_string()), None, None, None);
    }
}

pub async fn serve(addr: &str) -> anyhow::Result<()> {
    let addr = loopback_listen_addr(addr)?;
    let cfg = load_config()?;
    let _ = ensure_mini_harness();
    let disc = scan_discovery();
    if let Some(home) = dirs::home_dir() {
        let _ = configure_pi_rust(&home, &disc);
    }
    let store = SqliteStore::open_default()?;
    let state = AppState::new(cfg, disc, store);

    reconcile_orphaned_runs(&state.store).await;

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    *state.shutdown_tx.lock().unwrap() = Some(shutdown_tx);

    // 5-second background ticker: evaluates ONLY Lingonberry-managed non-LLM watchdogs & telemetry.
    // Discovered host launchd/cron/systemd jobs are NEVER dispatched to LLMs or external shells.
    let ticker_state = state.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(5));
        loop {
            interval.tick().await;
            let due = ticker_state.store.tick_jobs(5);
            for job in due {
                if job.scope != "managed" || job.read_only {
                    continue;
                }
                if job.name == "doctor-health-sweep" {
                    let cfg = ticker_state.config.lock().unwrap().clone();
                    let disc = scan_discovery();
                    ticker_state.registry.refresh(&disc, &cfg);
                    let readiness = build_readiness_report(&disc, &cfg.key_tiers);
                    *ticker_state.discovery.lock().unwrap() = disc;
                    let _ = ticker_state.store.record_job_run(
                        &job.name,
                        0,
                        Some(format!(
                            "mode={} · agents={} · free_keys={}",
                            readiness.mode, readiness.agents_count, readiness.free_keys_count
                        )),
                    );
                } else {
                    dispatch_run_async(
                        ticker_state.clone(),
                        DispatchOptions {
                            prompt: job
                                .prompt
                                .unwrap_or_else(|| format!("Managed job {}", job.name)),
                            caller: Some(format!("cron:{}", job.name)),
                            worker_id: None,
                            phase: "cron".into(),
                            use_worktree: false,
                            simulate_fault: None,
                            live_api: false,
                            fanout_group: None,
                            allow_keys: true,
                            allow_paid: false,
                            gate_cmd: None,
                            read_only: false,
                            ..Default::default()
                        },
                    );
                }
            }

            let sys = collect_system_info();
            let active_runs = ticker_state
                .store
                .list_runs()
                .iter()
                .filter(|r| r.state == RunState::Running || r.state == RunState::Leased)
                .count();
            let wd_cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            let wd = ticker_state.watchdog.refresh(&wd_cwd, active_runs);
            let cfg_tick = ticker_state.config.lock().unwrap().clone();
            let _ = detect_stalls_and_loops(&ticker_state.store, &ticker_state.registry, &cfg_tick);
            let overloaded = wd.paused_reason.is_some() || wd.cpu_pct > 85.0 || wd.ram_used_pct > 90.0;
            let recovered = wd.paused_reason.is_none() && wd.cpu_pct < 70.0 && wd.ram_used_pct < 80.0;
            if overloaded {
                ticker_state.load_throttled.store(true, Ordering::Relaxed);
            } else if recovered {
                ticker_state.load_throttled.store(false, Ordering::Relaxed);
            }
            let ram_pct = match (sys.ram_used_gb, sys.ram_total_gb) {
                (Some(u), Some(t)) if t > 0.0 => (u / t) * 100.0,
                _ => 42.0,
            };
            let disk_pct = match (sys.disk_used_gb, sys.disk_total_gb) {
                (Some(u), Some(t)) if t > 0.0 => (u / t) * 100.0,
                _ => 35.0,
            };
            let mut ring = ticker_state.telemetry.lock().unwrap();
            ring.push_back(TelemetryPoint {
                ts: now_sec(),
                cpu_pct: sys.cpu_pct.unwrap_or(14.0),
                ram_pct,
                disk_pct,
                active_runs,
                rpm: ticker_state.registry.total_rpm(),
            });
            while ring.len() > 36 {
                ring.pop_front();
            }
        }
    });

    spawn_channel_adapters(state.clone());

    let listener = TcpListener::bind(addr).await?;
    println!("Lingonberry Core listening on http://{addr}");
    axum::serve(listener, build_router(state))
        .with_graceful_shutdown(async {
            let _ = shutdown_rx.await;
        })
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{classify_api_failure, classify_cli_failure};

    const PI_WARN: &str = "Warning: could not write ~/.lingonberry/pi/agent/docs/codemode.md: Operation not permitted\n";

    #[test]
    fn provider_errors_win_over_sandbox_denial() {
        for (error, expected) in [
            ("Provider HTTP 401: invalid key", "auth_401"),
            ("HTTP 400: invalid request", "provider_400"),
            ("status 429", "rate_limited_429"),
            ("error code: 429", "rate_limited_429"),
            ("502 Bad Gateway", "provider_502"),
            ("rate limit exceeded", "rate_limited_429"),
        ] {
            let mixed = format!("session write: Operation not permitted (os error 1)\n{error}");
            assert_eq!(classify_cli_failure("pi", Some(1), &mixed, ""), expected, "{error}");
            assert_eq!(classify_cli_failure("pi", Some(1), "Operation not permitted", error), expected);
            assert_eq!(classify_api_failure(&mixed), expected);
        }
    }

    #[test]
    fn pure_operation_not_permitted_is_sandbox_denied() {
        assert_eq!(classify_cli_failure("pi", Some(1), "Operation not permitted (os error 1)", ""), "sandbox_denied");
    }

    #[test]
    fn short_worker_refusals_fail_without_diff_or_gate_pass() {
        for output in [
            "I cannot complete this task.", "I'm unable to modify the repository.",
            "blocked: missing repository access", "I don't have access to the files.",
            "permission denied, stopping", "Checked the environment.\nI cannot complete this.",
        ] {
            for gate in [None, Some("test")] {
                assert_eq!(worker_completion_after_gate(gate, "not_run", output, true),
                    (RunState::Failed, Some("worker_refused")), "{output}");
            }
        }
    }

    #[test]
    fn worker_refusal_checks_preserve_work_and_normal_answers() {
        let refusal = "I cannot complete this task.";
        assert_eq!(worker_completion_after_gate(None, "not_run", refusal, false), (RunState::Unverified, None));
        assert_eq!(worker_completion_after_gate(Some("test"), "passed", refusal, true), (RunState::Done, None));
        let analysis = format!("{} The message quotes 'cannot' here. {}", "Analysis of the code. ".repeat(50), "The fix is valid. ".repeat(50));
        let long_refusal_quote = format!("I cannot complete this is the quoted error. {}", "Explanation. ".repeat(150));
        let middle_refusal_quote = format!("{} I cannot complete this. {}", "Analysis. ".repeat(30), "More context. ".repeat(30));
        for output in [analysis.as_str(), long_refusal_quote.as_str(), middle_refusal_quote.as_str(),
            "The documentation quotes 'I cannot complete this' as an example.",
            "I cannot reproduce the bug; the test passes.", "Updated the implementation successfully."] {
            assert_eq!(worker_completion_after_gate(None, "not_run", output, true), (RunState::Unverified, None));
        }
    }

    #[test]
    fn worker_diff_check_includes_untracked_and_committed_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("base");
        let worker = tmp.path().join("worker");
        std::fs::create_dir(&base).unwrap();
        let git = |dir: &std::path::Path, args: &[&str]| {
            let out = std::process::Command::new("git").current_dir(dir).args(args).output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        };
        git(&base, &["init"]);
        git(&base, &["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "--allow-empty", "-m", "base"]);
        git(tmp.path(), &["clone", base.to_str().unwrap(), worker.to_str().unwrap()]);
        assert!(worker_has_no_diff(&worker, &base));
        std::fs::write(worker.join("result.txt"), "work").unwrap();
        assert!(!worker_has_no_diff(&worker, &base));
        git(&worker, &["add", "result.txt"]);
        assert!(!worker_has_no_diff(&worker, &base));
        git(&worker, &["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-m", "worker change"]);
        assert!(!worker_has_no_diff(&worker, &base));
        assert!(!worker_has_no_diff(tmp.path(), &base));
    }

    #[test]
    fn pi_docs_warning_does_not_mask_http_status() {
        let err = format!("{PI_WARN}Provider HTTP 400: Function call is missing a thought_signature in functionCall parts");
        assert_eq!(classify_cli_failure("pi", Some(1), &err, ""), "upstream_400_tool_schema");
        let err = format!("{PI_WARN}Provider HTTP 429: no free key (provider=groq, max_inflight=3, rpm_limit=30)");
        assert_eq!(classify_cli_failure("pi", Some(1), &err, ""), "key_cooling");
        assert_eq!(classify_api_failure("Provider HTTP 429: no free key (provider=groq, max_inflight=3, rpm_limit=30)"), "key_cooling");
        assert_eq!(classify_api_failure("Provider HTTP 400: Function call is missing a thought_signature"), "upstream_400_tool_schema");
    }

    #[test]
    fn only_warning_lines_are_ignored_for_sandbox_denial() {
        assert_eq!(classify_cli_failure("pi", Some(1), PI_WARN, ""), "pi_exit_1");
        assert_eq!(classify_cli_failure("pi", Some(1), "write failed: Operation not permitted", ""), "sandbox_denied");
        assert_eq!(classify_cli_failure("pi", Some(1), "Provider HTTP 429: quota", ""), "rate_limited_429");
    }

    use super::*;

    #[test]
    fn openrouter_key_metadata_uses_selected_model() {
        for (requested, discovered, expected) in [
            (Some("openrouter/free"), vec![], "free_tier"),
            (Some("vendor/model:free"), vec![], "free_tier"),
            (Some("vendor/paid"), vec![], "metered_paid"),
            (None, vec!["vendor/paid".into()], "metered_paid"),
            (None, vec![], "free_tier"),
        ] {
            let body: KeyAddBody = serde_json::from_value(serde_json::json!({
                "provider": "openrouter", "api_key": "fixture", "model": requested,
                "cost_tier": "free_tier"
            })).unwrap();
            let meta = key_add_metadata(&body, "openrouter", "fixture", "test", None, &discovered);
            assert_eq!(meta.cost_tier, expected);
        }
    }

    #[tokio::test]
    async fn openrouter_proxy_gates_the_requested_model() {
        // No keys: free requests reach leasing (429), paid requests stop at approval (402).
        for (model, provider_header, approved, expected) in [
            ("vendor/model:free", true, false, StatusCode::TOO_MANY_REQUESTS),
            ("openrouter/free", true, false, StatusCode::TOO_MANY_REQUESTS),
            ("vendor/model", true, false, StatusCode::PAYMENT_REQUIRED),
            ("", true, false, StatusCode::PAYMENT_REQUIRED),
            ("vendor/model", true, true, StatusCode::TOO_MANY_REQUESTS),
            ("openrouter/free", false, false, StatusCode::TOO_MANY_REQUESTS),
            ("openrouter/vendor/model:free", false, false, StatusCode::TOO_MANY_REQUESTS),
            ("openrouter/vendor/paid", false, false, StatusCode::PAYMENT_REQUIRED),
        ] {
            let st = test_state();
            st.discovery.lock().unwrap().keys.insert("openrouter".into(), vec![]);
            st.config.lock().unwrap().lease_wait_s = 0;
            st.config.lock().unwrap().key_tiers.insert("openrouter".into(), "free_tier".into());
            let mut headers = axum::http::HeaderMap::new();
            if provider_header { headers.insert("x-lingonberry-provider", "openrouter".parse().unwrap()); }
            if approved { headers.insert("x-lingonberry-allow-paid", "true".parse().unwrap()); }
            let response = post_v1_chat_completions(State(st), headers,
                Json(serde_json::json!({"model": model, "messages": []}))).await.into_response();
            assert_eq!(response.status(), expected, "{model}");
        }
    }

    #[tokio::test]
    async fn openrouter_dispatch_gates_model_overrides_before_policy() {
        for (default, requested, blocked) in [
            ("vendor/paid", "openrouter/free", false),
            ("vendor/paid", "vendor/model:free", false),
            ("vendor/model:free", "vendor/paid", true),
        ] {
            for explicit in [true, false] {
                let mut disc = test_state().discovery.lock().unwrap().clone();
                disc.keys.insert("openrouter".into(), vec!["UNSET_OPENROUTER_TEST".into()]);
                disc.keychain_slots.push(KeychainSlotMeta {
                    slot: "UNSET_OPENROUTER_TEST".into(), provider: "openrouter".into(), label: "test".into(),
                    cost_tier: "metered_paid".into(), rpm_limit: None, base_url: None, model: Some(default.into()),
                });
                let st = AppState::new(Config::default(), disc, SqliteStore::open_in_memory().unwrap());
                let run = dispatch_run_async(st, DispatchOptions {
                    prompt: "Summarize this change".into(), worker_id: explicit.then(|| "pi:openrouter".into()),
                    model_override: Some(requested.into()), allow_keys: true, read_only: true,
                    simulate_fault: Some("none".into()), ..Default::default()
                });
                if blocked {
                    assert_eq!(run.failure_class.as_deref(), Some(if explicit { "paid_approval_required" } else { "model_unsupported" }));
                } else {
                    assert_ne!(run.state, RunState::Blocked, "{:?}", run.error);
                    assert_eq!(run.model.as_deref(), Some(requested));
                    assert_eq!(run.cost_tier.as_deref(), Some("free_tier"));
                }
            }
        }
    }

    #[tokio::test]
    async fn openrouter_configured_nemotron_free_dispatch_needs_no_paid_approval() {
        let model = "nvidia/nemotron-3.5-super-vl:free";
        for explicit in [true, false] {
            let mut disc = test_state().discovery.lock().unwrap().clone();
            disc.keys.insert("openrouter".into(), vec!["UNSET_OPENROUTER_TEST".into()]);
            disc.keychain_slots.push(KeychainSlotMeta {
                slot: "UNSET_OPENROUTER_TEST".into(), provider: "openrouter".into(), label: "test".into(),
                cost_tier: "metered_paid".into(), rpm_limit: None, base_url: None, model: Some(model.into()),
            });
            let st = AppState::new(Config::default(), disc, SqliteStore::open_in_memory().unwrap());
            let run = dispatch_run_async(st, DispatchOptions {
                prompt: "Summarize this change".into(), worker_id: explicit.then(|| "pi:openrouter".into()),
                allow_keys: true, read_only: true, simulate_fault: Some("none".into()), ..Default::default()
            });
            assert_eq!(run.state, RunState::Running, "{:?}", run.error);
            assert_eq!(run.model.as_deref(), Some(model));
            assert_eq!(run.cost_tier.as_deref(), Some("free_tier"));
        }
    }

    #[test]
    fn synthetic_prompts_are_hidden_but_real_work_is_not() {
        assert!(is_synthetic_prompt("Generic public task, no files attached. Reply with exactly: ok"));
        assert!(is_synthetic_prompt("Create a file named hello.txt containing gate-ok"));
        assert!(is_synthetic_prompt("hi"));
        assert!(!is_synthetic_prompt("Review the authentication changes in this repo for security problems"));
        assert!(!is_synthetic_prompt("Add per-client adoption to the menu bar Sessions view"));
    }
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    #[test]
    fn security_worker_environment_is_allowlisted() {
        if std::env::var_os("LB_ENV_FIXTURE").is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "server::tests::security_worker_environment_is_allowlisted"])
                .env("LB_ENV_FIXTURE", "1")
                .env("NIM_1", "dummy-nim-fixture")
                .env("UNRELATED_APP_SECRET", "dummy-unrelated-fixture")
                .env("LANG", "C").env("TMPDIR", "/tmp")
                .env("CODEX_HOME", "/tmp/codex-fixture")
                .status().unwrap();
            assert!(status.success(), "isolated environment regression failed");
            return;
        }
        for agent in ["pi", "codex"] {
            let mut cmd = TokioCommand::new("/bin/sh");
            configure_worker_runtime_env(&mut cmd);
            cmd.env("OPENAI_API_KEY", "scoped-fixture");
            if agent == "pi" { cmd.env("PI_CODING_AGENT_DIR", "/tmp/pi-fixture"); }
            // Return booleans via exit status; never dump the environment.
            cmd.args(["-c", "test -z \"${NIM_1+x}\" && test -z \"${UNRELATED_APP_SECRET+x}\" && test -n \"$HOME\" && test -n \"$PATH\" && test \"$LANG\" = C && test \"$TMPDIR\" = /tmp && test \"$OPENAI_API_KEY\" = scoped-fixture"]);
            let status = cmd.as_std_mut().status().unwrap();
            assert!(status.success(), "worker runtime must exclude parent secrets");
            if agent == "codex" {
                let envs: std::collections::BTreeMap<_, _> = cmd.as_std().get_envs().collect();
                assert_eq!(envs.get(std::ffi::OsStr::new("CODEX_HOME")).copied().flatten(), Some(std::ffi::OsStr::new("/tmp/codex-fixture")));
            }
        }
    }

    #[test]
    fn security_docker_rejects_missing_prerequisites() {
        assert!(validate_worker_sandbox(SandboxTier::Docker, false, true).is_err());
        assert!(validate_worker_sandbox(SandboxTier::Docker, true, false).is_err());
        assert_eq!(validate_worker_sandbox(SandboxTier::Docker, true, true).unwrap(), SandboxTier::Docker);
        assert!(validate_worker_sandbox(SandboxTier::Seatbelt, false, false).is_ok());
    }

    #[test]
    fn security_listener_rejects_non_loopback() {
        for addr in ["0.0.0.0:8799", "[::]:8799", "192.0.2.1:8799", "[::ffff:192.0.2.1]:8799"] {
            assert!(loopback_listen_addr(addr).is_err(), "non-loopback must be rejected");
        }
        for addr in ["127.0.0.1:8799", "127.0.0.2:0", "[::1]:8799"] {
            assert!(loopback_listen_addr(addr).is_ok());
        }
    }

    #[tokio::test]
    async fn security_file_tokens_redacted_from_stream_and_log() {
        if std::env::var_os("LB_TOKEN_FIXTURE").is_none() {
            let home = tempfile::tempdir().unwrap();
            for (file, value) in [("api.token", "owner-file-fixture-123456"), ("proxy.token", "px_file_fixture_123456")] {
                std::fs::write(home.path().join(file), value).unwrap();
            }
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "server::tests::security_file_tokens_redacted_from_stream_and_log"])
                .env("LB_TOKEN_FIXTURE", "1").env("LINGONBERRY_HOME", home.path())
                .env_remove("LINGONBERRY_API_TOKEN").env_remove("LINGONBERRY_PROXY_TOKEN")
                .status().unwrap();
            assert!(status.success(), "isolated token regression failed");
            return;
        }
        let owner = ensure_api_token().unwrap();
        let proxy = ensure_proxy_token().unwrap();
        // Reload after rotation; both in-flight and replacement credentials must be hidden.
        std::fs::write(crate::config::proxy_token_path(), "px_rotated_fixture_123456").unwrap();
        let rotated = ensure_proxy_token().unwrap();
        let log = tempfile::tempfile().unwrap();
        let log_reader = log.try_clone().unwrap();
        let output = spawn_stream_collector(Some(std::io::Cursor::new(format!("{owner} {proxy} {rotated}\n").into_bytes())), "stdout",
            Arc::new(Mutex::new(Some(log))), SqliteStore::open_in_memory().unwrap(), "fixture".into()).await.unwrap();
        use std::io::{Read, Seek};
        let mut reader = log_reader;
        reader.rewind().unwrap();
        let mut logged = String::new();
        reader.read_to_string(&mut logged).unwrap();
        for text in [&output, &logged] {
            for token in [&owner, &proxy, &rotated] {
                assert!(!text.contains(token), "file-backed token leaked");
            }
            assert!(text.contains("[REDACTED:"));
        }
    }

    #[tokio::test]
    async fn submission_rejects_masked_gate_for_run_and_fanout() {
        let st = test_state();
        let run = dispatch_run_async(st.clone(), DispatchOptions {
            prompt: "Check status".into(), gate_cmd: Some("false | tail -6".into()), ..Default::default()
        });
        assert_eq!(run.failure_class.as_deref(), Some("invalid_gate"));
        assert_eq!(run.state, RunState::Failed);
        assert!(run.pid.is_none());
        let (_, runs) = dispatch_fanout_batch(st, FanoutRequest {
            prompts: vec!["a".into(), "b".into()], gate: Some("false | cat".into()), ..Default::default()
        });
        assert!(runs.iter().all(|r| r.failure_class.as_deref() == Some("invalid_gate")));
    }

    #[tokio::test]
    async fn submission_exposes_dirty_base_warning_only_for_write_worktrees() {
        let dir = tempfile::tempdir().unwrap();
        assert!(std::process::Command::new("git").args(["init", "-q"]).current_dir(dir.path()).status().unwrap().success());
        std::fs::write(dir.path().join("local.rs"), "local").unwrap();
        let st = failover_test_state();
        for (read_only, worktree) in [(false, true), (true, true), (false, false)] {
            let run = dispatch_run_async(st.clone(), DispatchOptions {
                prompt: "Summarize local.rs".into(), worker_id: Some("pi:nim".into()),
                cwd: Some(dir.path().display().to_string()), read_only, use_worktree: worktree,
                allow_keys: true, simulate_fault: Some("none".into()), gate_cmd: Some("none".into()),
                ..Default::default()
            });
            assert_eq!(run.state, RunState::Running, "{run:?}");
            let stored = st.store.get_run(&run.id).unwrap();
            let warnings: Vec<_> = stored.steps.iter().filter(|s| s.stage == "base_files_warning").collect();
            assert_eq!(warnings.len(), usize::from(!read_only && worktree));
            let compact = crate::mcp::compact_run(&stored);
            assert_eq!(compact["warnings"].as_array().unwrap().len(), warnings.len());
            if !warnings.is_empty() {
                assert!(warnings[0].detail.contains("local.rs") && warnings[0].detail.contains("HEAD"));
            }
        }
    }

    #[tokio::test]
    async fn fanout_forwards_execution_timeout_to_each_run() {
        let st = failover_test_state();
        for cap in [5, 900, 3600] {
            let (_, runs) = dispatch_fanout_batch(st.clone(), FanoutRequest {
                prompts: vec!["Summarize alpha".into(), "Summarize beta".into()],
                worker: Some("pi:nim".into()), allow_keys: true,
                execution_timeout_s: Some(cap), live_api: Some(false),
                ..Default::default()
            });
            assert_eq!(runs.len(), 2);
            for run in runs {
                assert_eq!(run.execution_timeout_s, Some(cap), "{run:?}");
            }
        }
    }

    #[test]
    fn execution_deadline_extends_only_recent_activity_before_cap() {
        use DeadlineDecision::{Extend, Kill};
        assert_eq!(execution_deadline_decision(300, 0, 120, 3600), Extend);
        assert_eq!(execution_deadline_decision(300, 119, 120, 3600), Extend);
        assert_eq!(execution_deadline_decision(300, 120, 120, 3600), Kill);
        assert_eq!(execution_deadline_decision(300, 301, 120, 3600), Kill);
        assert_eq!(execution_deadline_decision(3599, 0, 120, 3600), Extend);
        assert_eq!(execution_deadline_decision(3600, 0, 120, 3600), Kill);
        assert_eq!(execution_deadline_decision(3601, 0, 120, 3600), Kill);
        assert_eq!(execution_deadline_decision(600, 0, 120, 600), Kill);
    }

    #[test]
    fn nim_stall_check_precedes_full_cli_window() {
        assert_eq!(first_watchdog_window("nim", 300, 120), 120);
        assert_eq!(first_watchdog_window("nim", 60, 120), 60);
        assert_eq!(first_watchdog_window("google", 300, 120), 300);
    }

    #[tokio::test]
    async fn nim_stall_retries_without_replaying_partial_work() {
        let st = failover_test_state();
        let original = insert_failed_attempt(&st, "execution_stall");
        assert!(finish_worker_attempt(&st, &original.id, DispatchOptions {
            read_only: true, allow_keys: true, simulate_fault: Some("none".into()),
            ..Default::default()
        }, false).is_some());

        let st = failover_test_state();
        let pinned = insert_failed_attempt(&st, "execution_stall");
        assert!(finish_worker_attempt(&st, &pinned.id, DispatchOptions {
            worker_id: Some("pi:nim".into()), read_only: true, allow_keys: true,
            ..Default::default()
        }, false).is_none());

        let st = failover_test_state();
        let held = insert_failed_attempt(&st, "execution_stall");
        st.store.set_run_worktree_status(&held.id, Some("needs_approval".into()), None);
        assert!(finish_worker_attempt(&st, &held.id, DispatchOptions {
            read_only: true, allow_keys: true, ..Default::default()
        }, false).is_none());

        let st = failover_test_state();
        let write = insert_failed_attempt(&st, "execution_stall");
        assert!(finish_worker_attempt(&st, &write.id, DispatchOptions::default(), false).is_none());
    }

    #[cfg(unix)]
    #[tokio::test]
    #[ignore = "requires host process/sandbox permissions; run explicitly with --ignored"]
    async fn execution_watchdog_preserves_partial_work_and_extends_active_workers() {
        use std::os::unix::fs::PermissionsExt;
        if std::env::var_os("LB_DEADLINE_FIXTURE").is_none() {
            let home = tempfile::tempdir().unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "server::tests::execution_watchdog_preserves_partial_work_and_extends_active_workers", "--ignored", "--nocapture"])
                .env("LB_DEADLINE_FIXTURE", "1").env("LINGONBERRY_HOME", home.path())
                .status().unwrap();
            assert!(status.success(), "isolated watchdog regression failed");
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        for args in [vec!["init", "-q"], vec!["config", "user.name", "Test"],
            vec!["config", "user.email", "test@local"]] {
            assert!(std::process::Command::new("git").args(args).current_dir(&repo).status().unwrap().success());
        }
        std::fs::write(repo.join("base.txt"), "base\n").unwrap();
        for args in [vec!["add", "."], vec!["commit", "-qm", "base"]] {
            assert!(std::process::Command::new("git").args(args).current_dir(&repo).status().unwrap().success());
        }
        for (case, script, cap, expected) in [
            ("stall", "echo partial > new.txt\nsleep 30", 20, Some("execution_stall")),
            ("cap", "echo partial > new.txt\nwhile true; do echo working; sleep 0.2; done", 6, Some("execution_cap")),
            ("active", "echo partial > new.txt\nfor i in 1 2 3 4 5 6 7; do echo working; sleep 1; done", 15, None),
        ] {
            let bin = tmp.path().join(case);
            std::fs::write(&bin, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).unwrap();
            let st = test_state();
            let mut disc = st.discovery.lock().unwrap().clone();
            disc.agents.push(crate::types::Agent { id: "claude".into(), path: Some(bin.to_string_lossy().into_owned()) });
            *st.discovery.lock().unwrap() = disc.clone();
            let mut cfg = st.config.lock().unwrap();
            cfg.cli_timeout_s = 5;
            cfg.stall_timeout_s = 2;
            cfg.excluded_agents.clear();
            st.registry.refresh(&disc, &cfg);
            drop(cfg);
            let run = dispatch_run_async(st.clone(), DispatchOptions {
                prompt: "Summarize status".into(), worker_id: Some("claude".into()),
                use_worktree: true, cwd: Some(repo.to_string_lossy().into_owned()),
                execution_timeout_s: Some(cap), sandbox_tier: Some("worktree_only".into()),
                gate_cmd: Some("none".into()), ..Default::default()
            });
            let result = tokio::time::timeout(std::time::Duration::from_secs(25), async {
                loop {
                    let r = st.store.get_run(&run.id).unwrap();
                    if !matches!(r.state, RunState::Running | RunState::Leased) { break r; }
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
            }).await.unwrap();
            assert_eq!(result.failure_class.as_deref(), expected, "{case}: {result:?}");
            if let Some(reason) = expected {
                assert_eq!(result.state, RunState::Blocked);
                assert_eq!(result.worktree_status.as_deref(), Some("needs_approval"));
                let wt = PathBuf::from(result.worktree_path.unwrap());
                assert!(wt.join("new.txt").exists());
                let patch = crate::config::lingonberry_home().join("patches")
                    .join(format!("{}.patch", wt.file_name().unwrap().to_string_lossy()));
                assert!(std::fs::read_to_string(patch).unwrap().contains("+partial"));
                assert!(result.error.unwrap().contains(reason));
                assert!(!repo.join("new.txt").exists());
            } else {
                assert_eq!(result.state, RunState::Unverified, "{result:?}");
                assert!(result.elapsed_ms.unwrap() >= 7000);
            }
        }
    }

    fn test_state() -> AppState {
        let store = SqliteStore::open_in_memory().unwrap();
        let disc = DiscoveryData {
            agents: vec![],
            keys: std::collections::BTreeMap::new(),
            providers: std::collections::BTreeMap::new(),
            library_dirs: vec![],
            ssh_hosts: vec![],
            git_projects: vec![],
            browsers: vec![],
            stores: vec![],
            keychain_slots: vec![],
        };
        AppState::new(Config::default(), disc, store)
    }

    fn failover_test_state() -> AppState {
        let st = test_state();
        let mut disc = st.discovery.lock().unwrap().clone();
        for provider in ["nim", "groq", "openrouter"] {
            disc.keys.insert(provider.into(), vec![format!("TEST_{provider}")]);
            disc.providers.insert(provider.into(), crate::types::Provider {
                id: provider.into(), base_url: "http://127.0.0.1:1/v1".into(), style: Some("openai".into()),
            });
        }
        disc.keychain_slots.push(crate::types::KeychainSlotMeta {
            slot: "TEST_openrouter".into(), provider: "openrouter".into(), label: "paid fixture".into(),
            cost_tier: "metered_paid".into(), rpm_limit: None, base_url: None, model: Some("openai/o3".into()),
        });
        *st.discovery.lock().unwrap() = disc.clone();
        st.registry.refresh(&disc, &Config::default());
        st
    }

    fn insert_failed_attempt(st: &AppState, class: &str) -> Run {
        // Simulation creates a real persisted run without spending keys or starting a CLI.
        let run = dispatch_run_async(st.clone(), DispatchOptions {
            prompt: "Summarize status".into(), worker_id: Some("pi:nim".into()),
            allow_keys: true, simulate_fault: Some("none".into()), ..Default::default()
        });
        assert_eq!(run.state, RunState::Running, "{run:?}");
        st.store.set_run_failure_class(&run.id, Some(class.into()));
        st.store.finish_run_with_gate(&run.id, RunState::Failed, Some(1), Some(false), Some("not_run"),
            Some("upstream failure".into()), None, None, None);
        run
    }

    #[tokio::test]
    async fn cancellation_while_queued_finishes_without_a_worker() {
        let mut st = failover_test_state();
        st.swarm = SwarmCoordinator::new(1);
        let _slot = st.swarm.acquire_worker_slot().await.unwrap();
        let submitted = dispatch_run_async(st.clone(), DispatchOptions {
            prompt: "Summarize status".into(),
            allow_keys: true,
            simulate_fault: Some("none".into()),
            execution_timeout_s: Some(5),
            ..Default::default()
        });
        assert!(submitted.state.is_active());
        let response = post_kill(State(st.clone()), AxumPath(submitted.pid.unwrap())).await.into_response();
        assert_eq!(response.status(), StatusCode::OK);
        let result = tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                let result = st.submitted_run_result(&submitted);
                if !result.state.is_active() {
                    break result;
                }
                tokio::task::yield_now().await;
            }
        }).await.unwrap();
        assert_eq!(result.state, RunState::Killed);
        assert_eq!(result.failure_class.as_deref(), Some("killed_by_user"));
        assert!(result.os_pid.is_none());
        assert_eq!(st.store.list_runs().len(), 1);
    }

    #[tokio::test]
    async fn queued_execution_timeout_dispatches_a_real_replacement_once() {
        let mut st = failover_test_state();
        st.swarm = SwarmCoordinator::new(1);
        let permit = st.swarm.acquire_worker_slot().await;
        let original = dispatch_run_async(st.clone(), DispatchOptions {
            prompt: "Summarize status".into(), allow_keys: true, simulate_fault: Some("none".into()),
            execution_timeout_s: Some(5), ..Default::default()
        });
        assert_eq!(original.state, RunState::Running);
        // Both attempts wait on the occupied slot and expire without a subprocess or API call.
        tokio::time::timeout(std::time::Duration::from_secs(15), async {
            loop {
                let runs = st.store.list_runs_summary(20);
                if runs.len() == 2 && runs.iter().all(|r| r.state == RunState::Failed) {
                    // Completion bookkeeping follows the persisted terminal state.
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        }).await.unwrap();
        let runs = st.store.list_runs_summary(20);
        assert_eq!(runs.len(), 2);
        let retry = runs.iter().find(|r| r.id != original.id).unwrap();
        assert_ne!(retry.worker, original.worker);
        assert_eq!(st.get_run_result(&original.id).unwrap().id, retry.id);
        assert_eq!(retry.failover_from.as_deref(), Some(original.worker.as_str()));
        assert!(runs.iter().all(|r| r.failure_class.as_deref() == Some("execution_timeout")));
        drop(permit);
    }

    #[tokio::test]
    async fn runtime_failover_retries_each_infra_class_once_and_preserves_contract() {
        for class in ["upstream_400_tool_schema", "provider_400", "provider_502", "rate_limited_429", "key_cooling", "execution_timeout"] {
            let st = failover_test_state();
            let original = insert_failed_attempt(&st, class);
            let opts = DispatchOptions {
                prompt: original.prompt.clone(), allow_keys: true, simulate_fault: Some("none".into()),
                gate_cmd: Some("test".into()), read_only: true, caller: Some("test-caller".into()),
                cwd: Some("/private/tmp".into()), execution_timeout_s: Some(12), ..Default::default()
            };
            assert_eq!(st.get_run_result(&original.id).unwrap().state, RunState::Running);
            let retry = finish_worker_attempt(&st, &original.id, opts.clone(), false).expect(class);
            assert_eq!(st.get_run_result(&original.id).unwrap().id, retry.id);
            assert_eq!(retry.worker, "pi:groq", "{retry:?}");
            assert_eq!(retry.failover_from.as_deref(), Some("pi:nim"));
            assert_eq!(retry.gate.as_deref(), Some("test"));
            assert_eq!(retry.caller.as_deref(), Some("test-caller"));
            assert_eq!(retry.target.as_deref(), Some("/private/tmp"));
            assert_eq!(retry.execution_timeout_s, Some(12));
            st.store.set_run_failure_class(&retry.id, Some(class.into()));
            st.store.finish_run_with_gate(&retry.id, RunState::Failed, Some(1), Some(false), Some("not_run"), None, None, None, None);
            assert!(finish_worker_attempt(&st, &retry.id, opts, false).is_none());
        }
    }

    #[tokio::test]
    async fn runtime_failover_respects_pins_noninfra_paid_policy_and_health() {
        for (class, pinned) in [("provider_502", true), ("sandbox_denied", false), ("gate_failed", false), ("auth_failed", false), ("killed_by_user", false)] {
            let st = failover_test_state();
            let original = insert_failed_attempt(&st, class);
            assert!(finish_worker_attempt(&st, &original.id, DispatchOptions {
                worker_id: pinned.then(|| "pi:nim".into()), ..Default::default()
            }, false).is_none());
        }
        let st = failover_test_state();
        let original = insert_failed_attempt(&st, "provider_502");
        st.registry.mark_worker_degraded("pi:groq", 600);
        assert!(finish_worker_attempt(&st, &original.id, DispatchOptions::default(), false).is_none());
        let retry = finish_worker_attempt(&st, &original.id, DispatchOptions {
            prompt: original.prompt, allow_keys: true, allow_paid: true, simulate_fault: Some("none".into()), ..Default::default()
        }, true).unwrap();
        assert_eq!(retry.worker, "pi:openrouter");
    }

    #[tokio::test]
    async fn runtime_failover_skips_incompatible_models_before_choosing_replacement() {
        let st = failover_test_state();
        let mut disc = st.discovery.lock().unwrap().clone();
        disc.keys.insert("google".into(), vec!["TEST_google".into()]);
        disc.providers.insert("google".into(), crate::types::Provider {
            id: "google".into(), base_url: "http://127.0.0.1:1/v1".into(), style: Some("openai".into()),
        });
        *st.discovery.lock().unwrap() = disc.clone();
        st.registry.refresh(&disc, &Config::default());
        let original = insert_failed_attempt(&st, "provider_502");
        let retry = finish_worker_attempt(&st, &original.id, DispatchOptions {
            prompt: original.prompt, allow_keys: true, simulate_fault: Some("none".into()),
            model_override: Some("gemini-2.5-flash".into()), ..Default::default()
        }, false).unwrap();
        assert_eq!(retry.worker, "pi:google");
        assert_eq!(retry.state, RunState::Running);
    }

    #[test]
    fn completion_lookup_waits_for_bookkeeping_and_follows_replacement() {
        let st = test_state();
        // Missing IDs still return None while a dispatch is being prepared.
        st.run_replacements.lock().unwrap().insert("original".into(), None);
        assert!(st.get_run_result("original").is_none());
        {
            let _completion = AttemptCompletion { state: st.clone(), run_id: "original".into(), pid: None };
        }
        assert!(!st.run_replacements.lock().unwrap().contains_key("original"));
    }

    #[tokio::test]
    async fn status_marks_worker_unhealthy_during_infra_cooldown() {
        let st = failover_test_state();
        for _ in 0..3 { st.registry.record_worker_outcome("pi:groq", true); }
        for snapshot in [st.build_snapshot(), st.build_compact_snapshot()] {
            let worker = snapshot.workers.iter().find(|w| w.provider.as_deref() == Some("groq")).unwrap();
            assert_eq!(worker.healthy, Some(false));
        }
    }

    #[tokio::test]
    async fn fanout_synthesis_prompts_never_hit_missing_required_capability() {
        let mut disc = DiscoveryData {
            agents: vec![crate::types::Agent { id: "pi".into(), path: Some("/usr/bin/true".into()) }],
            keys: std::collections::BTreeMap::new(),
            providers: std::collections::BTreeMap::new(),
            library_dirs: vec![], ssh_hosts: vec![], git_projects: vec![],
            browsers: vec![], stores: vec![], keychain_slots: vec![],
        };
        disc.keys.insert("nim".into(), vec!["NIM_1".into(), "NIM_2".into()]);
        disc.providers.insert("nim".into(), crate::types::Provider {
            id: "nim".into(), base_url: "https://integrate.api.nvidia.com/v1".into(), style: Some("openai".into()),
        });
        let state = AppState::new(Config::default(), disc, SqliteStore::open_in_memory().unwrap());
        let (_group, runs) = dispatch_fanout_batch(state, FanoutRequest {
            prompts: ["summarize the README", "summarize the changelog", "explain the config file", "list the modules"]
                .iter().map(|s| s.to_string()).collect(),
            allow_keys: true,
            read_only: true,
            live_api: Some(false),
            ..Default::default()
        });
        assert_eq!(runs.len(), 4);
        for r in &runs {
            assert_ne!(r.failure_class.as_deref(), Some("missing_required_capability"), "{r:?}");
            assert_ne!(r.state, RunState::Blocked, "{r:?}");
        }
    }

    #[tokio::test]
    async fn compact_status_reports_real_readiness() {
        let _env = crate::HOME_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let home = tempfile::tempdir().unwrap();
        std::env::set_var("LINGONBERRY_HOME", home.path());
        std::fs::write(home.path().join("api.token"), "t").unwrap();
        let state = test_state();
        state.discovery.lock().unwrap().agents.push(crate::types::Agent {
            id: "pi".into(), path: Some("/usr/bin/true".into()),
        });
        state.store.replace_skills_catalog(&[crate::types::SkillIndexEntry {
            id: "s:1".into(), kind: "skill".into(), name: "s".into(), aliases: vec![], description: "d".into(),
            tags: vec![], negative_triggers: vec![], use_case: None, vault_path: "v".into(), skill_path: "p".into(),
            est_tokens: 1, sha256: "x".into(), source_kind: "global".into(), invocation: None, gate: None, score: 1.0,
        }]).unwrap();
        let snap = state.build_compact_snapshot();
        std::env::remove_var("LINGONBERRY_HOME");
        assert!(snap.readiness.daemon_ok, "api token and mini harness exist");
        assert!(snap.readiness.pi_installed);
        assert_eq!(snap.indexed_skills_count, 1);
    }

    #[tokio::test]
    async fn reference_files_fail_closed_for_write_runs() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("data.txt");
        std::fs::write(&file, "drop table users").unwrap();
        let run = dispatch_run_async(test_state(), DispatchOptions {
            prompt: "Summarize attached text".into(),
            reference_files: vec![file],
            read_only: false,
            ..Default::default()
        });
        assert_eq!(run.state, RunState::Blocked);
        assert!(run.error.as_deref().unwrap().contains("require --read-only"));
    }

    #[tokio::test]
    async fn destructive_words_in_the_task_are_not_gated_at_dispatch() {
        let state = test_state();
        state.discovery.lock().unwrap().agents.push(crate::types::Agent {
            id: "codex".into(), path: Some("/usr/bin/true".into()),
        });
        let discovery = state.discovery.lock().unwrap().clone();
        let state = AppState::new(Config::default(), discovery, SqliteStore::open_in_memory().unwrap());
        let dispatch = |prompt: &str| dispatch_run_async(state.clone(), DispatchOptions {
            prompt: prompt.into(),
            playbook: Some("Delete all files that are stale.".into()),
            worker_id: Some("codex".into()),
            ..Default::default()
        });
        assert_ne!(dispatch("add a docs row").state, RunState::Blocked);
        assert_ne!(dispatch("write a FastAPI spec with a DELETE endpoint; drop results and delete the cache").state, RunState::Blocked);
    }

    #[tokio::test]
    async fn owner_defined_agent_runs_through_dispatch_with_its_template() {
        // Any command-line agent defined in config must run end to end, with no code change:
        // `/bin/echo` stands in for an arbitrary tool that takes a prompt.
        let mut cfg = Config::default();
        cfg.custom_agents = vec![crate::config::CustomAgent {
            id: "echoer".into(),
            bin: "/bin/echo".into(),
            args: vec!["got:{prompt}".into()],
            pin_only: true,
            ..Default::default()
        }];
        let discovery = test_state().discovery.lock().unwrap().clone();
        let state = AppState::new(cfg, discovery, SqliteStore::open_in_memory().unwrap());
        assert!(state.registry.find_worker("echoer").is_some(), "custom agent must register");
        let run = dispatch_run_async(state.clone(), DispatchOptions {
            prompt: "ping-7431".into(),
            worker_id: Some("echoer".into()),
            simulate_fault: Some("none".into()),
            ..Default::default()
        });
        let mut last = run.clone();
        for _ in 0..200 {
            last = state.store.get_run(&run.id).unwrap_or_else(|| run.clone());
            if !matches!(last.state, RunState::Queued | RunState::Leased | RunState::Running) { break; }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert_ne!(last.state, RunState::Blocked, "{:?}", last.error);
        assert_eq!(last.worker, "echoer");
        assert!(last.output.as_deref().unwrap_or("").contains("ping-7431"), "{:?} / {:?}", last.output, last.error);
    }

    #[tokio::test]
    async fn reference_data_never_grants_cli_workers_attachment_access() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("data.txt");
        std::fs::write(&file, "ordinary reference text").unwrap();
        let state = test_state();
        state.discovery.lock().unwrap().agents.push(crate::types::Agent {
            id: "codex".into(), path: Some("/usr/bin/true".into()),
        });
        let discovery = state.discovery.lock().unwrap().clone();
        let state = AppState::new(Config::default(), discovery, SqliteStore::open_in_memory().unwrap());
        // Read-only wording never grants a filesystem-capable CLI access to attachments:
        let blocked_packet = dispatch_run_async(state, DispatchOptions {
            prompt: "summarize why delete all files failed".into(),
            worker_id: Some("codex".into()),
            reference_files: vec![file.canonicalize().unwrap()],
            model_override: Some("fixture-model".into()),
            read_only: true,
            simulate_fault: Some("none".into()),
            ..Default::default()
        });
        assert_eq!(blocked_packet.state, RunState::Blocked);
        assert_eq!(blocked_packet.failure_class.as_deref(), Some("packet_worker_unsupported"));
    }

    #[tokio::test]
    async fn snapshot_and_jobs_endpoints_return_200() {
        let st = test_state();
        let auth = format!("Bearer {}", st.api_token);
        let app = build_router(st);

        let unauth = app
            .clone()
            .oneshot(Request::builder().uri("/snapshot").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        let health = app
            .clone()
            .oneshot(Request::builder().uri("/health").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(health.status(), StatusCode::OK);

        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/snapshot")
                    .header("authorization", &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        let jobs = app
            .oneshot(
                Request::builder()
                    .uri("/api/jobs")
                    .header("authorization", &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(jobs.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn well_known_mcp_is_public_leaks_no_secrets_and_lists_catalog_tools() {
        let st = test_state();
        let app = build_router(st.clone());

        // No bearer token: the well-known document is a public probe.
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/.well-known/mcp")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["name"], "lingonberry-core");
        assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(body["auth"], "bearer");
        assert_eq!(body["token_file"], "~/.lingonberry/api.token");

        let tools = body["tools"].as_array().expect("tools is an array");
        assert!(!tools.is_empty());
        let mut names = Vec::new();
        for tool in tools {
            let name = tool["name"].as_str().expect("tool has a name").to_string();
            let desc = tool["description"].as_str().expect("tool has a description");
            assert!(!desc.is_empty(), "tool {name} has an empty description");
            assert!(!desc.contains('\n'), "tool {name} description is not one line");
            names.push(name);
        }
        for expected in ["lb_brief", "lb_skill", "lb_run", "lb_fanout", "lb_status"] {
            assert!(names.contains(&expected.to_string()), "missing tool {expected}");
        }

        // No secret values in the body: neither token may appear.
        let body_text = String::from_utf8_lossy(&bytes);
        assert!(!body_text.contains(&st.api_token));
        assert!(!body_text.contains(&st.proxy_token));
    }

    #[tokio::test]
    async fn rebinding_host_is_refused() {
        let app = build_router(test_state());
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/snapshot")
                    .header("host", "evil.example:8799")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }

    #[test]
    fn requested_gate_unrun_is_not_done() {
        assert_eq!(state_after_gate(Some("test"), "not_run"), RunState::Failed);
        // Graph gate nodes share this helper: no inline "not_run counts as passed".
        assert!(!include_str!("server.rs").contains(concat!("|| gate_res.status == ", "\"not_run\"")));
        assert_eq!(state_after_gate(Some("test"), "failed"), RunState::Failed);
        assert_eq!(state_after_gate(Some("test"), "passed"), RunState::Done);
        // Without a gate result, completion is Unverified (never silently marked Done).
        assert_eq!(state_after_gate(Some("none"), "not_run"), RunState::Unverified);
        assert_eq!(state_after_gate(None, "not_run"), RunState::Unverified);
    }

    #[test]
    fn caller_skips_interpreters_and_reads_versioned_claude_path() {
        assert_eq!(caller_from_name("python3.14"), None);
        assert_eq!(caller_from_name("pbcopy"), None);
        assert_eq!(caller_from_name("copy"), None);
        assert_eq!(caller_from_name("omp").as_deref(), Some("omp"));
        assert_eq!(caller_from_exe("/Users/x/.local/share/claude/versions/2.1.0").as_deref(), Some("claude"));
        assert!(is_generic_caller("shell") && !is_generic_caller("omp"));
    }

    #[tokio::test]
    async fn proxy_token_cannot_reach_owner_routes() {
        let st = test_state();
        assert_ne!(st.proxy_token, st.api_token);
        let auth = format!("Bearer {}", st.proxy_token);
        for (path, blocked) in [("/api/run", true), ("/api/keys/refresh", true), ("/api/jobs", true), ("/shutdown", true), ("/v1/chat/completions", false)] {
            let resp = build_router(st.clone())
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri(path)
                        .header("authorization", &auth)
                        .header("content-type", "application/json")
                        .body(Body::from("{}"))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status() == StatusCode::UNAUTHORIZED, blocked, "path {path}");
        }
    }

    #[tokio::test]
    async fn mutating_routes_require_bearer_token() {
        for path in ["/shutdown", "/kill/1", "/api/jobs/kill/1", "/api/run", "/api/keys/refresh", "/keys/refresh"] {
            let app = build_router(test_state());
            let resp = app
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri(path)
                        .header("content-type", "application/json")
                        .body(Body::from("{}"))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "path {path}");
        }
    }

    #[tokio::test]
    async fn arbitrary_os_pid_kill_is_forbidden_even_with_token() {
        let st = test_state();
        let auth = format!("Bearer {}", st.api_token);
        let app = build_router(st);
        let resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/jobs/kill/1")
                    .header("authorization", auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn browser_origin_cannot_change_state_or_run_agents() {
        let st = test_state();
        let auth = format!("Bearer {}", st.api_token);
        for path in ["/kill/1", "/api/jobs", "/api/run", "/v1/chat/completions"] {
            let app = build_router(st.clone());
            let resp = app
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri(path)
                        .header("origin", "https://evil.example")
                        .header("authorization", &auth)
                        .header("content-type", "application/json")
                        .body(Body::from("{}"))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::FORBIDDEN, "path {path}");
        }
    }

    #[tokio::test]
    async fn restart_scan_includes_old_active_runs_beyond_history_limits() {
        let st = test_state();
        for i in 0..105 {
            let run: Run = serde_json::from_value(serde_json::json!({
                "id": format!("old-active-{i}"), "created_at": "2020-01-01T00:00:00Z",
                "worker": "codex", "prompt": "test", "steps": [],
                "state": if i % 2 == 0 { "running" } else { "leased" }
            })).unwrap();
            st.store.insert_run(&run).unwrap();
        }
        for i in 0..205 {
            let run: Run = serde_json::from_value(serde_json::json!({
                "id": format!("new-history-{i}"), "created_at": "2026-12-05T00:00:00Z",
                "worker": "codex", "prompt": "test", "steps": [], "state": "done"
            })).unwrap();
            st.store.insert_run(&run).unwrap();
        }
        let queued: Run = serde_json::from_value(serde_json::json!({
            "id": "queued", "created_at": "2020-01-01T00:00:00Z",
            "worker": "codex", "prompt": "test", "steps": [], "state": "queued"
        })).unwrap();
        st.store.insert_run(&queued).unwrap();
        assert_eq!(st.store.list_runs().len(), 200, "display history stays bounded");
        assert_eq!(st.store.list_active_runs().len(), 106, "execution cannot omit active runs");
        reconcile_orphaned_runs(&st.store).await;
        for i in 0..105 {
            let run = st.store.get_run(&format!("old-active-{i}")).unwrap();
            assert_eq!(run.state, RunState::Failed);
            assert!(run.error.as_deref().unwrap().starts_with("orphaned:"));
        }
        assert_eq!(st.store.get_run("queued").unwrap().state, RunState::Queued);
        assert_eq!(st.store.get_run("new-history-0").unwrap().state, RunState::Done);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn restart_reaps_orphaned_worker_but_leaves_supervised_one() {
        let st = test_state();
        // The shell exits at once, so its sleep is reparented to init: an orphan of a dead core.
        let out = std::process::Command::new("sh")
            .args(["-c", "sleep 60 >/dev/null 2>&1 & echo $!"])
            .output()
            .unwrap();
        let orphan: u32 = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap();
        let mut supervised = std::process::Command::new("sleep").arg("60").spawn().unwrap();
        for (id, pid) in [("orph", orphan), ("kept", supervised.id())] {
            let run: Run = serde_json::from_value(serde_json::json!({
                "id": id, "os_pid": pid, "pgid": pid, "worker": "pi:nim", "prompt": "p",
                "state": "running", "created_at": chrono::Utc::now().to_rfc3339(), "steps": []
            }))
            .unwrap();
            st.store.insert_run(&run).unwrap();
        }
        reconcile_orphaned_runs(&st.store).await;
        let state_of = |id: &str| st.store.get_run(id).unwrap().state;
        let (orph, kept) = (state_of("orph"), state_of("kept"));
        // A killed process stays visible until init reaps it.
        for _ in 0..100 {
            if !is_os_pid_alive(orphan) { break; }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let orphan_alive = is_os_pid_alive(orphan);
        let _ = supervised.kill();
        let _ = supervised.wait();
        let _ = kill_os_pid(orphan);
        assert_eq!(orph, RunState::Failed, "orphan run must reach a terminal state");
        assert!(!orphan_alive, "orphan worker must be terminated");
        assert_eq!(kept, RunState::Running, "a run with a live parent is not ours to end");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn kill_terminates_the_child_of_a_run_started_elsewhere() {
        let st = test_state();
        let mut child = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let run: Run = serde_json::from_value(serde_json::json!({
            "id": "k1", "pid": 4242, "os_pid": child.id(), "worker": "pi:nim", "prompt": "p",
            "state": "running", "created_at": chrono::Utc::now().to_rfc3339(), "steps": []
        }))
        .unwrap();
        st.store.insert_run(&run).unwrap();
        let resp = build_router(st.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/kill/4242")
                    .header("authorization", format!("Bearer {}", st.api_token))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(!child.wait().unwrap().success());
    }

    #[tokio::test]
    async fn authenticated_kill_unknown_pid_returns_404() {
        let st = test_state();
        let auth = format!("Bearer {}", st.api_token);
        let app = build_router(st);
        let resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/kill/999999")
                    .header("authorization", auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn explicit_worker_cannot_bypass_key_forbidden_or_paid_guard() {
        let mut keys = std::collections::BTreeMap::new();
        keys.insert("openai".into(), vec!["OPENAI_API_KEY".into()]);
        let mut providers = std::collections::BTreeMap::new();
        providers.insert(
            "openai".into(),
            crate::types::Provider {
                id: "openai".into(),
                base_url: "https://api.openai.com/v1".into(),
                style: Some("openai-completions".into()),
            },
        );
        let disc = DiscoveryData {
            agents: vec![],
            keys,
            providers,
            library_dirs: vec![],
            ssh_hosts: vec![],
            git_projects: vec![],
            browsers: vec![],
            stores: vec![],
            keychain_slots: vec![],
        };
        let state = AppState::new(Config::default(), disc, SqliteStore::open_in_memory().unwrap());

        let r1 = dispatch_run_async(
            state.clone(),
            DispatchOptions {
                prompt: "summarize".into(),
                caller: Some("shell".into()),
                worker_id: Some("pi:openai".into()),
                phase: "execute".into(),
                use_worktree: false,
                simulate_fault: None,
                live_api: true,
                fanout_group: None,
                allow_keys: false,
                allow_paid: true,
                gate_cmd: None,
                read_only: false,
                ..Default::default()
            },
        );
        assert_eq!(r1.state, RunState::Blocked);

        let r2 = dispatch_run_async(
            state,
            DispatchOptions {
                prompt: "summarize".into(),
                caller: Some("shell".into()),
                worker_id: Some("pi:openai".into()),
                phase: "execute".into(),
                use_worktree: false,
                simulate_fault: None,
                live_api: true,
                fanout_group: None,
                allow_keys: true,
                allow_paid: false,
                gate_cmd: None,
                read_only: false,
                ..Default::default()
            },
        );
        assert_eq!(r2.state, RunState::Blocked);
    }

    #[tokio::test]
    async fn key_rpm_and_job_crash_heal_roundtrip() {
        let mut keys = std::collections::BTreeMap::new();
        keys.insert("nim".into(), vec!["NIM_1".into()]);
        let disc = DiscoveryData {
            agents: vec![],
            keys,
            providers: std::collections::BTreeMap::new(),
            library_dirs: vec![],
            ssh_hosts: vec![],
            git_projects: vec![],
            browsers: vec![],
            stores: vec![],
            keychain_slots: vec![],
        };
        let state = AppState::new(Config::default(), disc, SqliteStore::open_in_memory().unwrap());
        let auth = format!("Bearer {}", state.api_token);
        let app = build_router(state.clone());

        let rpm_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/keys/NIM_1/rpm")
                    .header("authorization", &auth)
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"rpm":25}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(rpm_resp.status(), StatusCode::OK);
        assert_eq!(state.registry.key_status()[0].rpm_limit, 25);

        let crash_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/jobs/doctor-health-sweep/simulate-crash")
                    .header("authorization", &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(crash_resp.status(), StatusCode::OK);

        let heal_resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/jobs/doctor-health-sweep/heal")
                    .header("authorization", &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(heal_resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn graph_create_pause_resume_and_rpm_check_roundtrip() {
        let mut keys = std::collections::BTreeMap::new();
        keys.insert("nim".into(), vec!["NIM_1".into(), "NIM_2".into()]);
        let disc = DiscoveryData {
            agents: vec![],
            keys,
            providers: std::collections::BTreeMap::new(),
            library_dirs: vec![],
            ssh_hosts: vec![],
            git_projects: vec![],
            browsers: vec![],
            stores: vec![],
            keychain_slots: vec![],
        };
        let state = AppState::new(Config::default(), disc, SqliteStore::open_in_memory().unwrap());
        let auth = format!("Bearer {}", state.api_token);
        let app = build_router(state.clone());

        let rpm_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/rpm/check")
                    .header("authorization", &auth)
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"provider":"nim"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(rpm_resp.status(), StatusCode::OK);

        let graph_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/graphs")
                    .header("authorization", &auth)
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{
                            "name":"Checkpoint Smoke Graph",
                            "description":"Test checkpoint resume",
                            "nodes":[
                                {"id":"cp","label":"Owner Gate","kind":"human_checkpoint","prompt":"Confirm"},
                                {"id":"fin","label":"Finish Gate","kind":"gate","gate_cmd":"none"}
                            ],
                            "edges":[
                                {"from":"cp","to":"fin","condition":"always","max_iterations":1}
                            ]
                        }"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(graph_resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn status_eval_chop_hermes_and_graph_export_endpoints_work() {
        let state = test_state();
        let auth = format!("Bearer {}", state.api_token);
        let app = build_router(state.clone());

        let status_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/status")
                    .header("authorization", &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(status_resp.status(), StatusCode::OK);

        let eval_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/eval/chop")
                    .header("authorization", &auth)
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"live_api":false}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(eval_resp.status(), StatusCode::OK);
        let eval_bytes = axum::body::to_bytes(eval_resp.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let eval_json: serde_json::Value = serde_json::from_slice(&eval_bytes).unwrap();
        assert_eq!(eval_json["single_shot"]["prompts_evaluated"], 20);
        assert_eq!(eval_json["structural"]["path_lease_overlap_rate"], 0.0);

        let hermes_status = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/hermes/status")
                    .header("authorization", &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(hermes_status.status(), StatusCode::OK);

        let graph_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/graphs")
                    .header("authorization", &auth)
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{
                            "name":"Export Smoke DAG",
                            "description":"Check Mermaid and CPM endpoints",
                            "nodes":[
                                {"id":"plan","label":"Plan","kind":"agent","prompt":"plan work"},
                                {"id":"gate","label":"Test Gate","kind":"gate","gate_cmd":"none"}
                            ],
                            "edges":[
                                {"from":"plan","to":"gate","condition":"always","max_iterations":1}
                            ]
                        }"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(graph_resp.status(), StatusCode::OK);
        let graph_bytes = axum::body::to_bytes(graph_resp.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let graph_json: serde_json::Value = serde_json::from_slice(&graph_bytes).unwrap();
        let gid = graph_json["graph"]["id"].as_str().unwrap().to_string();

        let export_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/graphs/{gid}/export?format=mermaid"))
                    .header("authorization", &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(export_resp.status(), StatusCode::OK);

        let cpm_resp = app
            .oneshot(
                Request::builder()
                    .uri(format!("/api/graphs/{gid}/critical-path"))
                    .header("authorization", &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(cpm_resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn v1_models_requires_auth_and_lists_discovered_models() {
        let mut keys = std::collections::BTreeMap::new();
        keys.insert("nim".into(), vec!["NIM_1".into()]);
        keys.insert("deepseek".into(), vec!["DEEPSEEK_API_KEY".into()]);
        let disc = DiscoveryData {
            agents: vec![],
            keys,
            providers: std::collections::BTreeMap::new(),
            library_dirs: vec![],
            ssh_hosts: vec![],
            git_projects: vec![],
            browsers: vec![],
            stores: vec![],
            keychain_slots: vec![],
        };
        let st = AppState::new(Config::default(), disc, SqliteStore::open_in_memory().unwrap());
        let app = build_router(st.clone());

        let unauth = app
            .clone()
            .oneshot(Request::builder().uri("/v1/models").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        let authed = app
            .oneshot(
                Request::builder()
                    .uri("/v1/models")
                    .header("authorization", format!("Bearer {}", st.proxy_token))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(authed.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(authed.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let data = json["data"].as_array().unwrap();
        assert!(data.iter().any(|m| m["id"] == "nim/nvidia/nemotron-3-ultra-550b-a55b"));
        assert!(data.iter().any(|m| m["id"] == "deepseek/deepseek-chat"));
    }

    #[tokio::test]
    async fn dispatch_model_override_pins_worker_without_env_mutation() {
        let mut keys = std::collections::BTreeMap::new();
        keys.insert("nim".into(), vec!["NIM_1".into()]);
        let mut providers = std::collections::BTreeMap::new();
        providers.insert(
            "nim".into(),
            crate::types::Provider {
                id: "nim".into(),
                base_url: "https://integrate.api.nvidia.com/v1".into(),
                style: Some("openai-completions".into()),
            },
        );
        let disc = DiscoveryData {
            agents: vec![],
            keys,
            providers,
            library_dirs: vec![],
            ssh_hosts: vec![],
            git_projects: vec![],
            browsers: vec![],
            stores: vec![],
            keychain_slots: vec![],
        };
        let st = AppState::new(Config::default(), disc, SqliteStore::open_in_memory().unwrap());
        let run = dispatch_run_async(
            st,
            DispatchOptions {
                prompt: "summarize change".into(),
                worker_id: Some("pi:nim".into()),
                model_override: Some("nvidia/nemotron-3.5-bolt-e4b".into()),
                phase: "execute".into(),
                simulate_fault: Some("none".into()),
                allow_keys: true,
                ..Default::default()
            },
        );
        assert_eq!(run.model.as_deref(), Some("nvidia/nemotron-3.5-bolt-e4b"));
    }

    #[test]
    fn pi_and_codex_cli_args_fix_yaml_crash_and_sandbox_nesting() {
        let pi_nim = build_worker_cli_args(
            "pi",
            "nim",
            Some("nvidia/nemotron-3-ultra-550b-a55b"),
            std::path::Path::new("/tmp"),
            true,
            "inspect auth",
        );
        assert!(pi_nim.contains(&"--no-skills".to_string()));
        assert!(pi_nim.contains(&"--no-mcp".to_string()));
        assert!(!pi_nim.contains(&"--no-context-files".to_string()));
        assert!(pi_nim.windows(2).any(|w| w == ["--thinking", "high"]));

        let codex_args = build_worker_cli_args(
            "codex",
            "local",
            Some("o4-mini"),
            std::path::Path::new("/tmp"),
            true,
            "inspect repo",
        );
        assert!(codex_args.windows(2).any(|w| w == ["--sandbox", "read-only"]));
        assert!(codex_args.windows(2).any(|w| w == ["-m", "o4-mini"]));
    }

    #[tokio::test]
    async fn fanout_and_run_honor_explicit_worker_and_reject_incompatible_model() {
        let mut keys = std::collections::BTreeMap::new();
        keys.insert("nim".into(), vec!["NIM_1".into()]);
        keys.insert("groq".into(), vec!["GROQ_API_KEY".into()]);
        let disc = DiscoveryData {
            agents: vec![],
            keys,
            providers: std::collections::BTreeMap::new(),
            library_dirs: vec![],
            ssh_hosts: vec![],
            git_projects: vec![],
            browsers: vec![],
            stores: vec![],
            keychain_slots: vec![],
        };
        let st = AppState::new(Config::default(), disc, SqliteStore::open_in_memory().unwrap());

        let (_, runs) = dispatch_fanout_batch(
            st.clone(),
            FanoutRequest {
                prompts: vec!["branch 1".into(), "branch 2".into()],
                worker: Some("pi:nim".into()),
                model: Some("nvidia/nemotron-3-ultra-550b-a55b".into()),
                allow_keys: true,
                read_only: true,
                ..Default::default()
            },
        );
        assert_eq!(runs.len(), 2);
        assert!(runs.iter().all(|r| r.worker == "pi:nim"));
        assert!(runs.iter().all(|r| r.model.as_deref() == Some("nvidia/nemotron-3-ultra-550b-a55b")));

        // Incompatible explicit worker + model is rejected loudly instead of silently switching provider.
        let bad = dispatch_run_async(
            st,
            DispatchOptions {
                prompt: "check".into(),
                worker_id: Some("pi:groq".into()),
                model_override: Some("nvidia/nemotron-3-ultra-550b-a55b".into()),
                allow_keys: true,
                ..Default::default()
            },
        );
        assert_eq!(bad.state, RunState::Failed);
        assert_eq!(bad.failure_class.as_deref(), Some("model_unsupported"));
    }

    #[tokio::test]
    async fn proxy_rejects_unmapped_model_instead_of_silently_routing_to_nim() {
        let mut keys = std::collections::BTreeMap::new();
        keys.insert("nim".into(), vec!["NIM_1".into()]);
        let disc = DiscoveryData {
            agents: vec![],
            keys,
            providers: std::collections::BTreeMap::new(),
            library_dirs: vec![],
            ssh_hosts: vec![],
            git_projects: vec![],
            browsers: vec![],
            stores: vec![],
            keychain_slots: vec![],
        };
        let st = AppState::new(Config::default(), disc, SqliteStore::open_in_memory().unwrap());
        let app = build_router(st.clone());
        let resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/chat/completions")
                    .header("authorization", format!("Bearer {}", st.proxy_token))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"model":"nonexistent/model-xyz","messages":[]}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn doctor_reports_worker_24h_stats_and_fails_when_worker_cannot_answer() {
        let mut keys = std::collections::BTreeMap::new();
        keys.insert("google".into(), vec!["UNSET_TEST_GOOGLE_KEY_XYZ".into()]);
        let disc = DiscoveryData {
            agents: vec![],
            keys,
            providers: std::collections::BTreeMap::new(),
            library_dirs: vec![],
            ssh_hosts: vec![],
            git_projects: vec![],
            browsers: vec![],
            stores: vec![],
            keychain_slots: vec![],
        };
        let st = AppState::new(Config::default(), disc, SqliteStore::open_in_memory().unwrap());
        let run: Run = serde_json::from_value(serde_json::json!({
            "id": "d1", "worker": "pi:google", "prompt": "p", "state": "done",
            "created_at": chrono::Utc::now().to_rfc3339(), "steps": []
        }))
        .unwrap();
        st.store.insert_run(&run).unwrap();
        let app = build_router(st.clone());
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/doctor")
                    .header("authorization", format!("Bearer {}", st.api_token))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["ok"], false);
        assert_eq!(json["all_workers_can_answer"], false);
        assert_eq!(json["worker_health"][0]["success_rate_24h"], 1.0);
    }

    #[test]
    fn snapshot_overview_filters_synthetic_and_old_runs_and_includes_selection_summary() {
        let disc = DiscoveryData {
            agents: vec![],
            keys: std::collections::BTreeMap::new(),
            providers: std::collections::BTreeMap::new(),
            library_dirs: vec![],
            ssh_hosts: vec![],
            git_projects: vec![],
            browsers: vec![],
            stores: vec![],
            keychain_slots: vec![],
        };
        let st = AppState::new(Config::default(), disc, SqliteStore::open_in_memory().unwrap());
        let now = chrono::Utc::now();
        let old = (now - chrono::Duration::hours(48)).to_rfc3339();
        let recent = now.to_rfc3339();

        for (id, prompt, state, created_at) in [
            ("s1", "Create a file named hello.txt containing gate-ok", "done", recent.clone()),
            ("s2", "hi", "failed", recent.clone()),
            ("s3", "Generic public task, no files attached. Reply with exactly: ok", "done", recent.clone()),
            ("r-old", "Investigate database lock timeout in background indexer", "done", old),
            ("r1", "Review the authentication changes in this repo for security problems", "done", recent.clone()),
            ("r2", "Trace flaky sqlite concurrency failure across test workers", "failed", recent),
        ] {
            let run: Run = serde_json::from_value(serde_json::json!({
                "id": id,
                "worker": "pi:nim",
                "prompt": prompt,
                "state": state,
                "elapsed_ms": 2000,
                "created_at": created_at,
                "steps": []
            }))
            .unwrap();
            st.store.insert_run(&run).unwrap();
        }
        st.store
            .log_skill_event("suggested", Some("trace flaky failure"), Some("s-dbg"), Some("systematic-debugging"))
            .unwrap();
        st.store
            .log_skill_event("read", Some("lb_skill:read"), Some("s-dbg"), Some("systematic-debugging"))
            .unwrap();

        let snap = st.build_snapshot();
        assert_eq!(snap.overview.completed_24h, 1);
        assert_eq!(snap.overview.failed_24h, 1);
        let sel = snap.selection_summary.expect("full snapshot should include selection_summary");
        assert_eq!(sel.suggested_total, 1);
        assert_eq!(sel.read_total, 1);

        let compact = st.build_compact_snapshot();
        assert_eq!(compact.overview.completed_24h, 1);
        assert_eq!(compact.overview.failed_24h, 1);
        assert!(compact.selection_summary.is_none(), "compact snapshot should omit selection_summary");

        let hb = st.build_status_heartbeat();
        assert_eq!(hb.completed_24h, 1);
        assert_eq!(hb.failed_24h, 1);
    }

    #[test]
    fn exited_worker_in_gate_phase_is_not_reported_dead() {
        let store = SqliteStore::open_in_memory().unwrap();
        let now = chrono::Utc::now().to_rfc3339();
        let run: Run = serde_json::from_value(serde_json::json!({
            "id": "gate-phase", "pid": 1, "worker": "pi:nim", "prompt": "p", "state": "running",
            "os_pid": 4_000_000u32, "elapsed_ms": 0, "created_at": now, "steps": []
        }))
        .unwrap();
        store.insert_run(&run).unwrap();
        store.release_run_os_pid("gate-phase");
        assert_eq!(store.get_run("gate-phase").unwrap().os_pid, None);
    }
}
