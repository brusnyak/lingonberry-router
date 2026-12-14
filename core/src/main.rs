use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use lingonberry_core::agents::{
    apply_self_config_targets, build_brief_response, build_brief_response_with_options,
    build_self_config_plan, format_brief_hook_text, remove_self_config_targets,
    route_prompt_with_context_mode, serialize_brief_under_limit, shared_http_client,
};
use lingonberry_core::check::{
    archive_skills_to_cold_vault, format_check_human_summary, restore_archived_skill,
    run_check_audit,
};
use lingonberry_core::chopper::run_chop_eval;
use lingonberry_core::config::{
    api_token_path, ensure_api_token, ensure_proxy_token, load_config, save_config,
    validate_config, write_default_config,
};
use lingonberry_core::cron::kill_os_pid;
use lingonberry_core::discovery::{
    configure_pi_rust, recommended_pi_install_cmd,
    redact_secrets, resolve_key_value_with_scope, scan_discovery,
    scan_discovery_with_scope,
};
use lingonberry_core::env_scope::{check_workspace_trust, resolve_env_scope, trust_workspace_dir};
use lingonberry_core::graph_builder::{critical_path_analysis, export_dot, export_mermaid};
use lingonberry_core::harness::{build_readiness_report_with_store, ensure_mini_harness, git_repo_root, WorktreeHandle};
use lingonberry_core::hermes::{
    apply_patch_proposal, build_hermes_summary, propose_from_recent_failures,
};
use lingonberry_core::hygiene::run_hygiene;
use lingonberry_core::library::{
    index_skill_catalog, list_prompts, read_cold_skill, render_prompt_template,
};
use lingonberry_core::mcp::{proxy_mcp_stdio_to_daemon, run_mcp_stdio};
use lingonberry_core::registry::Registry;
use lingonberry_core::server::{
    build_router, dispatch_fanout_batch, dispatch_run_async, serve, AppState, DispatchOptions,
    FanoutRequest,
};
use lingonberry_core::storage::SqliteStore;
use lingonberry_core::types::RunState;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};

const HELP_COMMANDS: &str = "Commands by task:

 - Choose:     brief, skills, prompts, route
 - Run:        run, fanout, inspect, kill, do
 - Wire up:    init, self-config, delegate-gate, mcp, serve, trust, provider
 - Diagnose:   doctor, discover, keys, check, hygiene
 - Improve:    hermes, graph, eval-chop";

#[derive(Parser)]
#[command(
    name = "lingonberry-core",
    version,
    about = "Local router: picks the skill, worker and model for a task, then gates the result",
    help_template = "{name} {version}\n{about}\n\nUsage: {usage}\n\n{before-help}Options:\n{options}{after-help}",
    before_help = HELP_COMMANDS,
    after_help = "\nExamples:\n  Pick assets for a task:\n    $ lingonberry-core brief \"fix flaky sqlite test\"\n\n  Run it on a free worker with a gate:\n    $ lingonberry-core run \"review auth guard\" --worker pi:nim --gate test\n\n  Check everything is wired:\n    $ lingonberry-core doctor\n\nRun `lingonberry-core <command> --help` for details."
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum SkillsSubcommand {
    /// Index cold skill vaults and mini-harness into SQLite FTS5 (metadata only)
    Index {
        #[arg(long)]
        cwd: Option<String>,
    },
    /// Lazy FTS5 search over indexed cold skills without loading bodies
    Search {
        query: String,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    /// Load one cold skill's body on demand
    Read {
        skill: String,
        #[arg(long, default_value_t = 12000)]
        max_bytes: usize,
    },
    /// Show verified recipe for a skill: invocation pattern, inputs, gate, output contract
    Recipe {
        name: String,
    },
    /// Lint skill directories for frontmatter and naming issues
    Lint {
        #[arg(value_name = "PATH")]
        paths: Vec<String>,
    },
 }

#[derive(Subcommand)]
enum PromptsSubcommand {
    /// List curated and custom prompt templates
    List {
        #[arg(long)]
        category: Option<String>,
        #[arg(long)]
        query: Option<String>,
        #[arg(long)]
        cwd: Option<String>,
    },
    /// Render a prompt template with key=value variables
    Render {
        id: String,
        #[arg(long = "var")]
        vars: Vec<String>,
        #[arg(long)]
        cwd: Option<String>,
    },
}

#[derive(Subcommand)]
enum KeysSubcommand {
    /// Refresh stored slots; preview emits only slot names and changed/unchanged verdicts
    Refresh {
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
enum ProviderSubcommand {
    /// Register an OpenAI-compatible provider: name, base URL, optional default model and cost tier
    Add {
        provider: String,
        #[arg(long)]
        label: Option<String>,
        #[arg(long)]
        base_url: Option<String>,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        cost_tier: Option<String>,
    },
    /// List registered providers and their key slots
    List,
}

#[derive(Subcommand)]
enum GraphSubcommand {
    /// Export a stored GraphBuilder DAG as Mermaid or DOT
    Export {
        id: String,
        #[arg(long, default_value = "mermaid")]
        format: String,
    },
    /// Compute two-pass CPM critical path and float slack for a stored DAG
    CriticalPath { id: String },
}

#[derive(Subcommand)]
enum HermesSubcommand {
    /// Print Hermes learning summary (FTS5 recall, priors, pending proposals)
    Status,
    /// Generate a skill/steering patch proposal from repeated recent failures
    Propose,
    /// Approve and apply a pending patch proposal safely into ~/.lingonberry/steering/
    Approve { id: String },
    /// Reject a pending patch proposal
    Reject { id: String },
}

#[derive(Subcommand)]
enum Commands {
    /// Re-sync persisted provider keys from configured fnox profiles and environment
    Keys {
        #[command(subcommand)]
        command: KeysSubcommand,
    },
    /// Register a new OpenAI-compatible provider so / can use it without raw HTTP calls
    Provider {
        #[command(subcommand)]
        command: ProviderSubcommand,
    },
    /// Initialize ~/.lingonberry/config.json, bearer token, mini-harness, and pi-rust proxy
    Init {
        #[arg(long)]
        force: bool,
        #[arg(long)]
        yes: bool,
        /// Interactive setup wizard (cold skill vaults, workspace trust, native MCP wiring)
        #[arg(long)]
        wizard: bool,
    },
    /// Read-only health & readiness check printed as JSON
    Doctor {
        /// Fail with exit 1 unless keys or local CLI workers are also ready to dispatch
        #[arg(long)]
        strict: bool,
        /// Optional project workspace directory to inspect trust & scoped fnox readiness
        #[arg(long)]
        cwd: Option<String>,
    },
    /// Print discovered agents, key slot names (never values), providers, and library dirs
    Discover {
        #[arg(long)]
        cwd: Option<String>,
        #[arg(long = "profile")]
        profiles: Vec<String>,
    },
    /// Compute routing receipt without executing any model
    Route {
        prompt: String,
        #[arg(long, default_value = "plan")]
        phase: String,
        #[arg(long, env = "ROUTER_CALLER")]
        caller: Option<String>,
        #[arg(long)]
        worktree: bool,
        #[arg(long)]
        read_only: bool,
        #[arg(long)]
        cwd: Option<String>,
        #[arg(long = "profile")]
        profiles: Vec<String>,
    },
    /// Dispatch one task through the router
    Run {
        /// Submit to the configured loopback daemon, print run ID, and return immediately
        #[arg(long)]
        submit: bool,
        /// Hard per-run wall-clock budget in seconds (clamped to 5..=3600)
        #[arg(long)]
        execution_timeout_s: Option<u64>,
        prompt: String,
        #[arg(long)]
        worker: Option<String>,
        #[arg(long, env = "ROUTER_CALLER")]
        caller: Option<String>,
        #[arg(long)]
        worktree: bool,
        #[arg(long)]
        live_api: bool,
        /// Model id for pi or CLI workers (e.g. nvidia/nemotron-3-ultra-550b-a55b)
        #[arg(long)]
        model: Option<String>,
        /// Verification gate command/preset to run before marking gate_passed (e.g. test, build, gitleaks, or custom cmd)
        #[arg(long)]
        gate: Option<String>,
        /// Approve metered/paid keys or open-ended execution
        #[arg(long)]
        approve: bool,
        /// Accept an unverified result as exit 0 (failed gates still fail)
        #[arg(long)]
        accept_unverified: bool,
        /// Enforce read-only / non-mutating intent
        #[arg(long)]
        read_only: bool,
        /// Data-only API packet: canonical UTF-8 files (max 8 / 64 KiB encoded); requires explicit worker/model. No CLI, tools, recall, hooks, gate or retry.
        #[arg(long = "reference-file", requires = "read_only")]
        reference_files: Vec<PathBuf>,
        /// Optional approved Kiro Spec ID locking overnight / scoped execution
        #[arg(long)]
        spec: Option<String>,
        /// Sandbox tier override (seatbelt | docker | worktree_only)
        #[arg(long)]
        sandbox: Option<String>,
        /// Workspace path for scoped git/fnox/skill resolution
        #[arg(long)]
        cwd: Option<String>,
        /// Scoped fnox profiles (comma or repeated `-P` style)
        #[arg(long = "profile")]
        profiles: Vec<String>,
    },
    /// Delegate a task to a worker: plan via brief, then run through the normal dispatch path
    Do {
        /// Task description to delegate to the worker
        task: String,
        /// Enforce read-only / non-mutating intent (no worktree and no default gate)
        #[arg(long)]
        read_only: bool,
        /// Verification gate command/preset (defaults to test when a manifest is present and not read-only)
        #[arg(long)]
        gate: Option<String>,
        /// Worker id to pin (default pi:nim)
        #[arg(long)]
        worker: Option<String>,
        /// Model id for pi or CLI workers
        #[arg(long)]
        model: Option<String>,
        /// Workspace path for scoped git/fnox/skill resolution
        #[arg(long)]
        cwd: Option<String>,
        /// Print the resolved plan as JSON and exit without running anything
        #[arg(long)]
        dry_run: bool,
    },
    /// Dispatch multiple prompts in parallel across pooled keys/workers
    Fanout {
        prompts: Vec<String>,
        /// Hard execution cap per branch, including verification (5 to 3600 seconds)
        #[arg(long, value_parser = clap::value_parser!(u64).range(5..=3600))]
        execution_timeout_s: Option<u64>,
        /// Explicit worker id to pin across all fanout branches (e.g. pi:nim)
        #[arg(long)]
        worker: Option<String>,
        /// Model id for pi or CLI workers
        #[arg(long)]
        model: Option<String>,
        #[arg(long, env = "ROUTER_CALLER")]
        caller: Option<String>,
        #[arg(long)]
        gate: Option<String>,
        #[arg(long)]
        worktree: bool,
        #[arg(long)]
        read_only: bool,
        #[arg(long)]
        approve: bool,
        /// Accept an unverified result as exit 0 (failed gates still fail)
        #[arg(long)]
        accept_unverified: bool,
        #[arg(long)]
        cwd: Option<String>,
        #[arg(long = "profile")]
        profiles: Vec<String>,
    },
    /// Terminate a running session and its worker process group (by run ID or PID)
    Kill {
        /// Run ID, router PID, or child OS PID
        target: String,
    },
    /// Inspect full session details, streamed logs, and isolated worktree diff for a run ID
    Inspect {
        /// Run ID
        id: String,
    },
    /// Preview, apply, or remove native MCP + UserPromptSubmit brief hook wiring across Claude, Codex, OpenCode
    SelfConfig {
        #[arg(long)]
        apply: bool,
        #[arg(long)]
        remove: bool,
    },
    /// Cryptographically trust or inspect a project workspace for scoped fnox/.env isolation
    Trust {
        path: Option<String>,
        #[arg(long = "profile")]
        profiles: Vec<String>,
        #[arg(long)]
        revoke: bool,
        #[arg(long)]
        status: bool,
    },
    /// Search and lazily inspect cold/uninstalled skill vaults without context bloat
    Skills {
        #[command(subcommand)]
        action: SkillsSubcommand,
    },
    /// List and render structured prompt templates
    Prompts {
        #[command(subcommand)]
        action: PromptsSubcommand,
    },
    /// Enforce DB retention, worktree pruning, and memory deduplication hygiene
    Hygiene {
        #[arg(long)]
        vacuum: bool,
    },
    /// Compact skill/command/hook/loop brief + failure hints (<1.5 KB) for planning context
    Brief {
        #[arg(default_value = "")]
        task: String,
        /// Approve sending this task and matched asset metadata to NVIDIA NIM (local-only by default)
        #[arg(long)]
        rerank: bool,
        #[arg(long)]
        hook: bool,
    },
    /// PreToolUse hook for the subagent tool: reads hook JSON on stdin, prints router guidance
    DelegateGate,
    /// Run the 20-prompt empirical prompt-chopping benchmark (SingleShot vs Structural vs LlmDagPlanner)
    EvalChop {
        #[arg(long)]
        live_api: bool,
    },
    /// Export Mermaid/DOT diagrams or critical-path metrics for a GraphBuilder DAG
    Graph {
        #[command(subcommand)]
        action: GraphSubcommand,
    },
    /// Inspect or apply Hermes self-improving steering patches and routing priors
    Hermes {
        #[command(subcommand)]
        action: HermesSubcommand,
    },
    /// Start the loopback HTTP server
    Serve {
        #[arg(default_value = "127.0.0.1:8799")]
        addr: String,
    },
    /// Pre-flight audit of always-loaded context bloat, skill telemetry, cold archiving, and optional task brief
    Check {
        /// Workspace path to scan (or task description if path is omitted)
        path: Option<String>,
        /// Optional task description to embed a <1.5 KB top-3 skill brief
        task: Option<String>,
        /// Apply cold-vault archival for flagged targets (--archive <name>... or --all-stale)
        #[arg(long)]
        apply: bool,
        /// Specific stale or duplicate skill names/IDs to archive into ~/.lingonberry/archive/skills/
        #[arg(long = "archive")]
        archive: Vec<String>,
        /// Archive all flagged stale_unused and duplicate skills (requires --apply)
        #[arg(long)]
        all_stale: bool,
        /// Restore an archived skill back to its original path verbatim
        #[arg(long)]
        restore: Option<String>,
        /// Unused day threshold before flagging skills as stale
        #[arg(long, default_value_t = 30)]
        stale_days: u64,
        /// Output machine-readable JSON instead of compact summary
        #[arg(long)]
        json: bool,
    },
    /// Run stdio JSON-RPC 2.0 MCP tool server (5 lean tools: lb_brief, lb_skill, lb_run, lb_fanout, lb_status)
    Mcp,
}

fn prompt_line(label: &str) -> String {
    print!("{label}");
    let _ = io::stdout().flush();
    let mut buf = String::new();
    let _ = io::stdin().read_line(&mut buf);
    buf.trim().to_string()
}

fn default_gate(cwd: Option<&Path>, read_only: bool) -> Option<String> {
    if read_only {
        return None;
    }
    let Some(cwd) = cwd else {
        return None;
    };
    for name in ["Cargo.toml", "core/Cargo.toml", "package.json", "Package.swift"] {
        if cwd.join(name).is_file() {
            return Some("test".to_string());
        }
    }
    None
}

async fn run_subcommand(
    submit: bool,
    execution_timeout_s: Option<u64>,
    prompt: String,
    worker: Option<String>,
    caller: Option<String>,
    worktree: bool,
    live_api: bool,
    gate: Option<String>,
    approve: bool,
    accept_unverified: bool,
    read_only: bool,
    reference_files: Vec<PathBuf>,
    spec: Option<String>,
    sandbox: Option<String>,
    model: Option<String>,
    cwd: Option<String>,
    profiles: Vec<String>,
    playbook: Option<String>,
) -> Result<()> {
    let cfg = load_config()?;
    if submit {
        // The daemon owns the runtime/process. Never spawn locally as a fallback.
        anyhow::ensure!(reference_files.is_empty(), "--submit does not support --reference-file");
        let cwd = std::fs::canonicalize(cwd.as_deref().unwrap_or("."))?;
        let token = std::fs::read_to_string(api_token_path())?;
        let response = shared_http_client()
            .post(format!("http://127.0.0.1:{}/api/run", cfg.port))
            .bearer_auth(token.trim())
            .timeout(std::time::Duration::from_secs(10))
            .json(&serde_json::json!({
                "prompt": prompt, "caller": caller, "worker": worker, "model": model,
                "worktree": worktree && !read_only, "live_api": live_api, "gate": gate,
                "approve": approve, "read_only": read_only, "spec_id": spec,
                "sandbox_tier": sandbox, "cwd": cwd, "fnox_profiles": profiles,
                "execution_timeout_s": execution_timeout_s, "auto_promote": false,
            })).send().await?.error_for_status()?;
        let result: serde_json::Value = response.json().await?;
        let run: lingonberry_core::types::Run = serde_json::from_value(result["run"].clone())?;
        anyhow::ensure!(matches!(run.state, RunState::Running | RunState::Leased),
            "submission rejected: {}", run.error.as_deref().unwrap_or(run.state.as_str()));
        println!("{}", run.id);
        return Ok(());
    }
    let store = SqliteStore::open_default()?;
    let cwd_path = cwd.as_deref().map(PathBuf::from);
    let scope = resolve_env_scope(cwd_path.as_deref(), &profiles, None, &[], &cfg, &store);
    let disc = if scope.trusted && (cwd_path.is_some() || !profiles.is_empty()) {
        scan_discovery_with_scope(Some(&scope))
    } else {
        scan_discovery()
    };
    let wait_s = 2 * execution_timeout_s.unwrap_or(3600).clamp(5, 3600) + 65;
    let state = AppState::new(cfg, disc, store);
    let _ = build_router(state.clone());
    let run = dispatch_run_async(
        state.clone(),
        DispatchOptions {
            execution_timeout_s,
            prompt,
            caller,
            worker_id: worker,
            model_override: model,
            phase: "execute".into(),
            use_worktree: worktree && !read_only,
            simulate_fault: None,
            live_api,
            fanout_group: None,
            allow_keys: true,
            allow_paid: approve,
            allow_apply: approve,
            gate_cmd: gate,
            read_only,
            reference_files,
            path_globs: None,
            sandbox_tier: sandbox,
            spec_id: spec,
            parent_run_id: None,
            cwd,
            fnox_profiles: profiles,
            playbook,
            ..Default::default()
        },
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(wait_s);
    while state.submitted_run_result(&run).state.is_active()
        && std::time::Instant::now() < deadline
    {
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    }
    let final_run = state.submitted_run_result(&run);
    for step in final_run.steps.iter().filter(|s| s.stage == "base_files_warning") {
        eprintln!("warning: {}", step.detail);
    }
    match final_run.state {
        RunState::Done => {
            if let Some(output) = &final_run.output {
                print!("{output}");
            } else {
                println!("{}", serde_json::to_string_pretty(&final_run)?);
            }
        }
        RunState::Unverified => {
            if let Some(output) = &final_run.output {
                print!("{output}");
            } else {
                println!("{}", serde_json::to_string_pretty(&final_run)?);
            }
            eprintln!("[unverified] no verification gate passed");
            if !accept_unverified {
                std::process::exit(1);
            }
        }
        RunState::Killed => {
            eprintln!(
                "killed: {}",
                final_run.error.unwrap_or_else(|| "interrupted".to_string())
            );
            std::process::exit(130);
        }
        RunState::Failed | RunState::Escalated | RunState::Blocked => {
            eprintln!(
                "{}",
                final_run.error.unwrap_or_else(|| "run failed".to_string())
            );
            std::process::exit(1);
        }
        _ => {
            eprintln!("run timed out waiting for completion");
            std::process::exit(1);
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    lingonberry_core::discovery::ensure_tool_path();
    let cli = Cli::parse();
    match cli.command {
        Commands::Keys { command: KeysSubcommand::Refresh { dry_run } } => {
            let cfg = load_config()?;
            let results = lingonberry_core::keys_refresh::refresh(&cfg, dry_run)?;
            if !dry_run {
                // Key cooldowns live in the daemon. Reuse its authenticated reset route.
                let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(2)).build()?;
                let token = match std::env::var("LINGONBERRY_API_TOKEN").ok().filter(|v| !v.trim().is_empty()) {
                    Some(token) => Some(token),
                    None => match std::fs::read_to_string(api_token_path()) {
                        Ok(token) => Some(token),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                        Err(_) => anyhow::bail!("keys refreshed, but cannot read owner token for cooldown reset"),
                    },
                };
                if let Some(token) = token {
                    let disc = scan_discovery();
                    for name in disc.keys.values().flatten() {
                        let mut url = reqwest::Url::parse(&format!("http://127.0.0.1:{}/api/keys/", cfg.port))?;
                        url.path_segments_mut().map_err(|_| anyhow::anyhow!("invalid daemon URL"))?.pop_if_empty().push(name).push("reset");
                        match client.post(url).bearer_auth(token.trim()).send().await {
                            Ok(response) if response.status().is_success() || response.status() == reqwest::StatusCode::NOT_FOUND => {},
                            Ok(_) => anyhow::bail!("keys refreshed, but daemon rejected cooldown reset"),
                            Err(e) if e.is_connect() => break, // No running daemon means no live cooldowns.
                            Err(_) => anyhow::bail!("keys refreshed, but daemon cooldown reset failed"),
                        }
                    }
                } else {
                    match client.get(format!("http://127.0.0.1:{}/health", cfg.port)).send().await {
                        Err(e) if e.is_connect() => {},
                        _ => anyhow::bail!("keys refreshed, but owner token unavailable for daemon cooldown reset"),
                    }
                }
            }
            for result in results { println!("{} {}", result.slot, result.verdict); }
        }
        Commands::Provider { command: ProviderSubcommand::Add { provider, label, base_url, model, cost_tier } } => {
            use std::io::{BufRead, IsTerminal};
            let stdin = std::io::stdin();
            if stdin.is_terminal() {
                anyhow::bail!("pipe the provider API key on stdin");
            }
            let mut key = String::new();
            stdin.lock().read_line(&mut key)?;
            if key.trim().is_empty() {
                anyhow::bail!("provider API key on stdin was empty");
            }
            let cfg = load_config()?;
            let response = shared_http_client()
                .post(format!("http://127.0.0.1:{}/api/keys/add", cfg.port))
                .bearer_auth(ensure_api_token()?)
                .json(&serde_json::json!({
                    "provider": provider, "label": label, "base_url": base_url,
                    "model": model, "cost_tier": cost_tier, "api_key": key.trim(),
                }))
                .send().await
                .context("could not reach the local router daemon")?;
            let status = response.status();
            let payload: serde_json::Value = response.json().await?;
            if !status.is_success() || payload["ok"] != true {
                anyhow::bail!("provider registration failed ({status}): {}",
                    redact_secrets(payload["error"].as_str().unwrap_or("no error detail")).replace(key.trim(), "[redacted]"));
            }
            let slot = payload["slot"].as_str().context("router did not return a key slot")?;
            println!("provider '{provider}' registered as {slot}");
        }
        Commands::Provider { command: ProviderSubcommand::List } => {
            let disc = scan_discovery();
            for (prov, names) in &disc.keys {
                println!("{}: {} key slots", prov, names.len());
            }
        }
        Commands::Init { force, yes, wizard } => {
            let cfg_path = write_default_config(force)?;
            let _ = ensure_api_token()?;
            let _ = ensure_proxy_token()?;
            let _ = ensure_mini_harness();
            let store = SqliteStore::open_default().or_else(|_| SqliteStore::open_in_memory())?;
            let mut cfg = load_config()?;

            if wizard {
                let vaults_raw = prompt_line(
                    "Cold skill vault folder paths (comma-separated, leave blank to skip): ",
                );
                if !vaults_raw.is_empty() {
                    cfg.skill_vault_paths = vaults_raw
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                    let _ = save_config(&cfg);
                }

                let cur_dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
                let trust_ans = prompt_line(&format!(
                    "Trust workspace {} for scoped fnox/.env/skills? [y/N]: ",
                    cur_dir.display()
                ));
                if matches!(trust_ans.to_ascii_lowercase().as_str(), "y" | "yes") {
                    let prof_raw = prompt_line("Optional fnox profiles for this workspace (comma-separated): ");
                    let profiles: Vec<String> = prof_raw
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                    let _ = trust_workspace_dir(&cur_dir, profiles, &store);
                }
            }

            let disc = scan_discovery();
            let _ = index_skill_catalog(&cfg, &disc, None, &store);
            let mut applied = BTreeSet::new();
            let plan = build_self_config_plan(&disc, &cfg, &applied);
            if wizard || yes {
                let apply_ans = if yes {
                    "y".to_string()
                } else {
                    prompt_line(
                        "Wire native MCP tools + UserPromptSubmit brief hook into Claude/Codex/OpenCode now? [Y/n]: ",
                    )
                };
                if apply_ans.is_empty() || matches!(apply_ans.to_ascii_lowercase().as_str(), "y" | "yes") {
                    let all_paths: BTreeSet<String> = plan.targets.iter().map(|t| t.path.clone()).collect();
                    for p in apply_self_config_targets(&plan, &all_paths) {
                        applied.insert(p);
                    }
                }
            }

            if let Some(home) = dirs::home_dir() {
                let _ = configure_pi_rust(&home, &disc);
            }
            let readiness = build_readiness_report_with_store(&disc, &cfg, &store);
            let mut pi_install_note: Option<String> = None;
            if !readiness.pi_installed {
                if let Some((prog, args)) = recommended_pi_install_cmd() {
                    pi_install_note = Some(format!(
                        "optional: pi is not installed; to add it run `{prog} {}`",
                        args.join(" ")
                    ));
                }
            }
            let refreshed_plan = build_self_config_plan(&disc, &cfg, &applied);
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": true,
                    "config_path": cfg_path,
                    "readiness": readiness,
                    "pi_install": pi_install_note,
                    "self_config": refreshed_plan
                }))?
            );
        }
        Commands::Doctor { strict, cwd } => {
            let cfg = load_config()?;
            validate_config(&cfg)?;
            let store = SqliteStore::open_default().or_else(|_| SqliteStore::open_in_memory())?;
            let cwd_path = cwd.as_deref().map(PathBuf::from);
            let scope = resolve_env_scope(cwd_path.as_deref(), &[], None, &[], &cfg, &store);
            let disc = if scope.trusted && cwd_path.is_some() {
                scan_discovery_with_scope(Some(&scope))
            } else {
                scan_discovery()
            };
            let _ = index_skill_catalog(&cfg, &disc, cwd_path.as_deref(), &store);
            let reg = Registry::with_store(&disc, &cfg, store.clone());
            let workers = reg.list_workers();
            let readiness = build_readiness_report_with_store(&disc, &cfg, &store);
            let token_ok = api_token_path().exists();
            let trust = cwd_path
                .as_deref()
                .map(|p| check_workspace_trust(p, &store));
            let stats_24h = store.worker_24h_stats();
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
                && all_workers_can_answer
                && (!strict || (readiness.dispatch_ready && all_workers_can_answer));
            let needs_keys = workers.is_empty();
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": ok,
                    "daemon_ok": readiness.daemon_ok,
                    "dispatch_ready": readiness.dispatch_ready,
                    "all_workers_can_answer": all_workers_can_answer,
                    "token_ok": token_ok,
                    "needs_keys": needs_keys,
                    "port": cfg.port,
                    "agents": disc.agents.len(),
                    "keys": disc.keys.values().map(Vec::len).sum::<usize>(),
                    "workers": workers.len(),
                    "worker_health": worker_health,
                    "readiness": readiness,
                    "workspace_trust": trust,
                }))?
            );
            if !ok {
                std::process::exit(1);
            }
        }
        Commands::Discover { cwd, profiles } => {
            let cfg = load_config()?;
            let store = SqliteStore::open_default().or_else(|_| SqliteStore::open_in_memory())?;
            let cwd_path = cwd.as_deref().map(PathBuf::from);
            let scope = resolve_env_scope(cwd_path.as_deref(), &profiles, None, &[], &cfg, &store);
            let disc = if cwd_path.is_some() || !profiles.is_empty() {
                scan_discovery_with_scope(Some(&scope))
            } else {
                scan_discovery()
            };
            let reg = Registry::with_store(&disc, &cfg, store.clone());
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "scope": scope,
                    "discovery": disc,
                    "workers": reg.list_workers()
                }))?
            );
        }
        Commands::Route {
            prompt,
            phase,
            caller,
            worktree,
            read_only,
            cwd,
            profiles,
        } => {
            let cfg = load_config()?;
            let store = SqliteStore::open_default().or_else(|_| SqliteStore::open_in_memory())?;
            let cwd_path = cwd.as_deref().map(PathBuf::from);
            let scope = resolve_env_scope(cwd_path.as_deref(), &profiles, None, &[], &cfg, &store);
            let disc = if scope.trusted && (cwd_path.is_some() || !profiles.is_empty()) {
                scan_discovery_with_scope(Some(&scope))
            } else {
                scan_discovery()
            };
            let reg = Registry::with_store(&disc, &cfg, store.clone());
            let allow_paid = !cfg.paid_keys_require_approval;
            let receipt = route_prompt_with_context_mode(
                &prompt,
                &phase,
                caller.as_deref(),
                &disc,
                &reg,
                &cfg,
                worktree && !read_only,
                true,
                allow_paid,
                Some(&store),
                cwd_path.as_deref(),
                read_only,
            );
            println!("{}", serde_json::to_string_pretty(&receipt)?);
        }
        Commands::Run {
            submit,
            execution_timeout_s,
            prompt,
            worker,
            caller,
            worktree,
            live_api,
            gate,
            approve,
            accept_unverified,
            read_only,
            reference_files,
            spec,
            sandbox,
            model,
            cwd,
            profiles,
        } => {
            run_subcommand(
                submit,
                execution_timeout_s,
                prompt,
                worker,
                caller,
                worktree,
                live_api,
                gate,
                approve,
                accept_unverified,
                read_only,
                reference_files,
                spec,
                sandbox,
                model,
                cwd,
                profiles,
                None,
            )
            .await?
        }
        Commands::Do {
            task,
            read_only,
            gate,
            worker,
            model,
            cwd,
            dry_run,
        } => {
            let cfg = load_config()?;
            let store = SqliteStore::open_default().or_else(|_| SqliteStore::open_in_memory())?;
            let cwd_path = cwd.as_deref().map(PathBuf::from);

            let worker = worker.unwrap_or_else(|| "pi:nim".to_string());
            let worktree = !read_only;
            let gate = gate.or_else(|| default_gate(Some(cwd_path.as_deref().unwrap_or(Path::new("."))), read_only));

            let resp = build_brief_response(&task, false, &cfg, &store).await;
            let prompt = task;
            let picked = resp.hits.first().cloned();
            let playbook: Option<String> = picked
                .as_ref()
                .and_then(|hit| std::fs::read_to_string(&hit.path).ok())
                .map(|text| text.chars().take(4000).collect());

            if dry_run {
                let payload = serde_json::json!({
                    "worker": worker,
                    "model": model,
                    "worktree": worktree,
                    "gate": gate,
                    "prompt": prompt,
                    "playbook": playbook,
                });
                println!("{}", serde_json::to_string_pretty(&payload)?);
                return Ok(());
            }

            let log = |event: &str| {
                if let (Some(hit), Some(_)) = (&picked, &playbook) {
                    if std::env::var("LINGONBERRY_NO_TELEMETRY").as_deref() != Ok("1") {
                        let _ = store.log_skill_event(event, Some("do"), Some(&hit.id), Some(&hit.name));
                    }
                }
            };
            log("read");
            let gated = gate.is_some();
            run_subcommand(
                false,
                None,
                prompt,
                Some(worker),
                None,
                worktree,
                false,
                gate,
                false,
                false,
                read_only,
                vec![],
                None,
                None,
                model,
                cwd,
                vec![],
                playbook.clone(),
            )
            .await?;
            // `run_subcommand` exits the process unless the run finished.
            if gated {
                log("used");
            }
        }
        Commands::Fanout {
            execution_timeout_s,
            worker,
            model,
            prompts,
            caller,
            gate,
            worktree,
            read_only,
            approve,
            accept_unverified,
            cwd,
            profiles,
        } => {
            let cfg = load_config()?;
            let store = SqliteStore::open_default()?;
            let cwd_path = cwd.as_deref().map(PathBuf::from);
            let scope = resolve_env_scope(cwd_path.as_deref(), &profiles, None, &[], &cfg, &store);
            let disc = if scope.trusted && (cwd_path.is_some() || !profiles.is_empty()) {
                scan_discovery_with_scope(Some(&scope))
            } else {
                scan_discovery()
            };
            let wait_s = 2 * execution_timeout_s.unwrap_or(3600) + 65;
            let state = AppState::new(cfg, disc, store);
            let (_group, dispatched) = dispatch_fanout_batch(
                state.clone(),
                FanoutRequest {
                    execution_timeout_s,
                    prompts,
                    caller,
                    worker,
                    model,
                    gate,
                    worktree,
                    allow_keys: true,
                    allow_paid: approve,
                    allow_apply: approve,
                    read_only,
                    live_api: Some(true),
                    parent_run_id: None,
                    cwd,
                    fnox_profiles: profiles,
                },
            );
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(wait_s);
            while std::time::Instant::now() < deadline
                && dispatched.iter().any(|run| state.submitted_run_result(run).state.is_active())
            {
                tokio::time::sleep(std::time::Duration::from_millis(80)).await;
            }
            let final_runs: Vec<_> = dispatched.iter().map(|run| state.submitted_run_result(run)).collect();
            println!("{}", serde_json::to_string_pretty(&final_runs)?);
            if final_runs.is_empty() || final_runs.iter().any(|r| {
                r.state != RunState::Done && !(accept_unverified && r.state == RunState::Unverified)
            }) {
                std::process::exit(1);
            }
        }
        Commands::Kill { target } => {
            let cfg = load_config()?;
            let store = SqliteStore::open_default()?;
            let runs = store.list_runs();
            let numeric = target.parse::<u32>().ok();
            let found = runs.into_iter().find(|r| {
                r.id == target
                    || (numeric.is_some() && (r.pid == numeric || r.os_pid == numeric))
            });
            let mut killed_via_daemon = false;
            let token = ensure_api_token().ok();
            let cancel_pid = found.as_ref().and_then(|r| r.pid).or(numeric);
            if let (Some(pid), Some(tok)) = (cancel_pid, token) {
                let url = format!("http://127.0.0.1:{}/api/kill/{pid}", cfg.port);
                if let Ok(resp) = shared_http_client()
                    .post(&url)
                    .bearer_auth(tok)
                    .send()
                    .await
                {
                    killed_via_daemon = resp.status().is_success();
                }
            }
            let mut killed_local = false;
            if let Some(ref run) = found {
                #[cfg(unix)]
                if let Some(pg) = run.pgid.filter(|&g| g > 1) {
                    let pg_arg = format!("-{pg}");
                    let _ = std::process::Command::new("kill")
                        .args(["-TERM", &pg_arg])
                        .output();
                }
                if let Some(os_pid) = run.os_pid {
                    killed_local = kill_os_pid(os_pid);
                }
                if matches!(run.state, RunState::Running | RunState::Leased) {
                    store.set_run_failure_class(&run.id, Some("killed_by_user".into()));
                    store.finish_run_with_gate(
                        &run.id,
                        RunState::Killed,
                        None,
                        None,
                        Some("not_run"),
                        Some(format!("killed by user (target {target})")),
                        None,
                        None,
                        None,
                    );
                }
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": killed_via_daemon || killed_local || found.is_some(),
                    "target": target,
                    "run_id": found.as_ref().map(|r| &r.id),
                    "killed_via_daemon": killed_via_daemon,
                    "killed_local": killed_local,
                }))?
            );
            if !killed_via_daemon && !killed_local && found.is_none() {
                std::process::exit(1);
            }
        }
        Commands::Inspect { id } => {
            let store = SqliteStore::open_default()?;
            let Some(run) = store.get_run(&id) else {
                eprintln!("run '{id}' not found");
                std::process::exit(1);
            };
            let log_tail = run
                .log_path
                .as_deref()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .map(|raw| redact_secrets(&raw));
            let wt_diff = run.worktree_path.as_deref().and_then(|wt| {
                let wt_path = PathBuf::from(wt);
                if !wt_path.exists() {
                    return None;
                }
                let root = run
                    .target
                    .as_deref()
                    .map(PathBuf::from)
                    .and_then(|p| git_repo_root(&p))
                    .unwrap_or_else(|| wt_path.clone());
                let handle = WorktreeHandle {
                    repo_root: root,
                    worktree_path: wt_path,
                };
                Some(serde_json::json!({
                    "changed_files": handle.changed_files(),
                    "diff": handle.diff_patch(32_768),
                }))
            });
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "run": run,
                    "log": log_tail,
                    "worktree": wt_diff,
                }))?
            );
        }
        Commands::SelfConfig { apply, remove } => {
            let cfg = load_config()?;
            let disc = scan_discovery();
            let mut applied = BTreeSet::new();
            let plan = build_self_config_plan(&disc, &cfg, &applied);
            if remove {
                let removed = remove_self_config_targets(&plan);
                let refreshed = build_self_config_plan(&disc, &cfg, &applied);
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "removed": removed,
                        "plan": refreshed,
                    }))?
                );
            } else {
                if apply {
                    let all_paths: BTreeSet<String> =
                        plan.targets.iter().map(|t| t.path.clone()).collect();
                    for p in apply_self_config_targets(&plan, &all_paths) {
                        applied.insert(p);
                    }
                }
                let refreshed = build_self_config_plan(&disc, &cfg, &applied);
                println!("{}", serde_json::to_string_pretty(&refreshed)?);
            }
        }
        Commands::Trust {
            path,
            profiles,
            revoke,
            status,
        } => {
            let store = SqliteStore::open_default()?;
            let target = path
                .map(PathBuf::from)
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            if revoke {
                let canonical = lingonberry_core::env_scope::canonical_workspace_path(&target);
                let ok = store.remove_trusted_workspace(&canonical.to_string_lossy());
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "ok": ok,
                        "revoked": canonical,
                        "trusted_workspaces": store.list_trusted_workspaces(),
                    }))?
                );
            } else if status {
                let st = check_workspace_trust(&target, &store);
                println!("{}", serde_json::to_string_pretty(&st)?);
            } else {
                let ws = trust_workspace_dir(&target, profiles, &store)?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "ok": true,
                        "workspace": ws,
                    }))?
                );
            }
        }
        Commands::Skills { action } => {
            let cfg = load_config()?;
            let store = SqliteStore::open_default().or_else(|_| SqliteStore::open_in_memory())?;
            let disc = scan_discovery();
            match action {
                SkillsSubcommand::Index { cwd } => {
                    let cwd_path = cwd
                        .as_deref()
                        .map(PathBuf::from)
                        .filter(|p| check_workspace_trust(p, &store).trusted);
                    let entries = index_skill_catalog(&cfg, &disc, cwd_path.as_deref(), &store);
                    let vectors = match cfg.smart_select.then(lingonberry_core::smart::Nim::from_env).flatten() {
                        Some(nim) => {
                            let (added, failed) = lingonberry_core::smart::index_vectors(&nim, &store).await;
                            serde_json::json!({"added": added, "failed": failed})
                        }
                        None => serde_json::Value::Null,
                    };
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "ok": true,
                            "vectors": vectors,
                            "indexed": entries.len(),
                            "entries": entries,
                        }))?
                    );
                }
                SkillsSubcommand::Search { query, limit } => {
                    if store.count_skills() == 0 {
                        let _ = index_skill_catalog(&cfg, &disc, None, &store);
                    }
                    let hits = store.search_skills_fts(&query, limit);
                    let results: Vec<serde_json::Value> = hits
                        .into_iter()
                        .map(|r| {
                            serde_json::json!({
                                "id": r.id,
                                "name": r.name,
                                "description": r.description,
                                "score": r.score,
                                "source_kind": r.source_kind,
                            })
                        })
                        .collect();
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "query": query,
                            "total_indexed": store.count_skills(),
                            "results": results,
                        }))?
                    );
                }
                SkillsSubcommand::Recipe { name } => {
                    if store.count_skills() == 0 {
                        let _ = index_skill_catalog(&cfg, &disc, None, &store);
                    }
                    match store.get_skill_by_id_or_name(&name) {
                        Some(entry) => {
                            let recipe = serde_json::json!({
                                "skill": entry.name,
                                "id": entry.id,
                                "source_kind": entry.source_kind,
                                "description": entry.description,
                                "invocation": format!("lingonberry-core skills read {} --max-bytes 12000", entry.name),
                                "inputs": format!("skill id or name: '{}'", entry.name),
                                "gate": "read-only",
                                "output": "skill body (redacted), truncated to max_bytes",
                                "est_tokens": entry.est_tokens,
                                "tags": entry.tags,
                            });
                            println!(
                                "{}",
                                serde_json::to_string_pretty(&recipe)?
                            );
                        }
                        None => {
                            eprintln!("skill '{name}' not found");
                            std::process::exit(1);
                        }
                    }
                }
                SkillsSubcommand::Read { skill, max_bytes } => {
                    if store.count_skills() == 0 {
                        let _ = index_skill_catalog(&cfg, &disc, None, &store);
                    }
                    match read_cold_skill(&store, &skill, max_bytes) {
                        Some(doc) => println!("{}", serde_json::to_string_pretty(&doc)?),
                        None => {
                            eprintln!("skill '{skill}' not found");
                            std::process::exit(1);
                        }
                    }
                }
                SkillsSubcommand::Lint { paths } => {
                    let exit_code = lingonberry_core::lint::run_cli(paths);
                    std::process::exit(exit_code);
                }
            }
        }
        Commands::Prompts { action } => {
            let cfg = load_config()?;
            let store = SqliteStore::open_default().or_else(|_| SqliteStore::open_in_memory())?;
            match action {
                PromptsSubcommand::List {
                    category,
                    query,
                    cwd,
                } => {
                    let cwd_path = cwd
                        .as_deref()
                        .map(PathBuf::from)
                        .filter(|p| check_workspace_trust(p, &store).trusted);
                    let list = list_prompts(&cfg, cwd_path.as_deref(), category.as_deref(), query.as_deref());
                    println!("{}", serde_json::to_string_pretty(&list)?);
                }
                PromptsSubcommand::Render { id, vars, cwd } => {
                    let cwd_path = cwd
                        .as_deref()
                        .map(PathBuf::from)
                        .filter(|p| check_workspace_trust(p, &store).trusted);
                    let mut map = BTreeMap::new();
                    for item in vars {
                        if let Some((k, v)) = item.split_once('=') {
                            map.insert(k.trim().to_string(), v.to_string());
                        }
                    }
                    match render_prompt_template(&id, &map, &cfg, cwd_path.as_deref()) {
                        Some(rendered) => println!("{}", serde_json::to_string_pretty(&rendered)?),
                        None => {
                            eprintln!("prompt template '{id}' not found");
                            std::process::exit(1);
                        }
                    }
                }
            }
        }
        Commands::Hygiene { vacuum } => {
            let cfg = load_config()?;
            let store = SqliteStore::open_default()?;
            let report = run_hygiene(
                &store,
                cfg.hygiene_retention_days,
                cfg.hygiene_worktree_days,
                true,
                vacuum,
            );
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        Commands::Brief { task, rerank, hook } => {
            let mut resolved_task = task.trim().to_string();
            if resolved_task.is_empty() {
                use std::io::Read;
                let mut buf = String::new();
                let _ = io::stdin().read_to_string(&mut buf);
                let trimmed = buf.trim();
                if trimmed.starts_with('{') {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed) {
                        resolved_task = v["prompt"]
                            .as_str()
                            .or_else(|| v["user_prompt"].as_str())
                            .or_else(|| v["task"].as_str())
                            .unwrap_or("")
                            .trim()
                            .to_string();
                    }
                } else {
                    resolved_task = trimmed.to_string();
                }
            }
            if resolved_task.is_empty() {
                if hook {
                    return Ok(());
                }
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "task": "",
                        "hits": [],
                        "abstained": true,
                        "reranked": false
                    }))?
                );
                return Ok(());
            }

            let mut cfg = load_config()?;
            // A hook runs on every prompt: word search only, so nothing leaves the machine or waits.
            let rerank = rerank && !hook;
            if hook {
                cfg.smart_select = false;
            }
            if hook && lingonberry_core::agents::is_quiet_prompt(&resolved_task) {
                return Ok(());
            }
            let store = SqliteStore::open_default().or_else(|_| SqliteStore::open_in_memory())?;
            let mut resp = build_brief_response(&resolved_task, rerank, &cfg, &store).await;
            if hook {
                lingonberry_core::agents::quiet_hook_filter(&mut resp);
                if let Some(txt) = format_brief_hook_text(&resp) {
                    println!("{txt}");
                }
            } else {
                let color = std::env::var_os("NO_COLOR").is_none();
                if std::io::stdout().is_terminal() {
                    print!("{}", lingonberry_core::style::render_brief(&resp, color));
                } else {
                    println!("{}", serialize_brief_under_limit(&resp, 1500));
                }
            }
        }
        Commands::DelegateGate => {
            use std::io::Read;
            let mut buf = String::new();
            let _ = io::stdin().read_to_string(&mut buf);
            let Ok(v) = serde_json::from_str::<serde_json::Value>(buf.trim()) else {
                return Ok(());
            };
            let input = v.get("tool_input").cloned().unwrap_or_default();
            let text = format!(
                "{} {}",
                input.get("description").and_then(|x| x.as_str()).unwrap_or(""),
                input.get("prompt").and_then(|x| x.as_str()).unwrap_or("")
            );
            let task: String = text.chars().take(400).collect();
            let cfg = load_config().unwrap_or_default();
            if cfg.delegation_mode == "off" || task.trim().is_empty() {
                return Ok(());
            }
            let store = SqliteStore::open_default().or_else(|_| SqliteStore::open_in_memory())?;
            let resp = build_brief_response_with_options(&task, false, &cfg, &store, None, false).await;
            let marker = lingonberry_core::config::lingonberry_home().join("gate-seen");
            let key = format!("{:x}\n", {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                task.hash(&mut h);
                h.finish()
            });
            let seen = std::fs::read_to_string(&marker).map(|s| s.contains(key.trim())).unwrap_or(false);
            if let Some(out) = lingonberry_core::agents::delegate_gate_decision(&cfg.delegation_mode, &input, &resp, seen) {
                if !seen {
                    use std::io::Write;
                    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&marker) {
                        let _ = f.write_all(key.as_bytes());
                    }
                }
                println!("{out}");
            }
        }
        Commands::EvalChop { live_api } => {
            let report = run_chop_eval(live_api);
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        Commands::Graph { action } => {
            let store = SqliteStore::open_default().or_else(|_| SqliteStore::open_in_memory())?;
            match action {
                GraphSubcommand::Export { id, format } => {
                    let Some(graph) = store.get_graph(&id) else {
                        eprintln!("graph '{id}' not found");
                        std::process::exit(1);
                    };
                    let out = if format.eq_ignore_ascii_case("dot")
                        || format.eq_ignore_ascii_case("graphviz")
                    {
                        export_dot(&graph)
                    } else {
                        export_mermaid(&graph)
                    };
                    println!("{out}");
                }
                GraphSubcommand::CriticalPath { id } => {
                    let Some(graph) = store.get_graph(&id) else {
                        eprintln!("graph '{id}' not found");
                        std::process::exit(1);
                    };
                    println!("{}", serde_json::to_string_pretty(&critical_path_analysis(&graph))?);
                }
            }
        }
        Commands::Hermes { action } => {
            let cfg = load_config().unwrap_or_default();
            let store = SqliteStore::open_default().or_else(|_| SqliteStore::open_in_memory())?;
            match action {
                HermesSubcommand::Status => {
                    let summary = build_hermes_summary(&store, &cfg);
                    let proposals = store.list_patch_proposals();
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "summary": summary,
                            "proposals": proposals,
                        }))?
                    );
                }
                HermesSubcommand::Propose => {
                    let proposal = propose_from_recent_failures(&store);
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "ok": proposal.is_some(),
                            "proposal": proposal,
                        }))?
                    );
                }
                HermesSubcommand::Approve { id } => {
                    let prop = apply_patch_proposal(&store, &cfg, &id, true)?;
                    println!("{}", serde_json::to_string_pretty(&prop)?);
                }
                HermesSubcommand::Reject { id } => {
                    let prop = apply_patch_proposal(&store, &cfg, &id, false)?;
                    println!("{}", serde_json::to_string_pretty(&prop)?);
                }
            }
        }
        Commands::Serve { addr } => {
            serve(&addr).await?;
        }
        Commands::Check {
            path,
            task,
            apply,
            archive,
            all_stale,
            restore,
            stale_days,
            json,
        } => {
            let cfg = load_config().unwrap_or_default();
            let store = SqliteStore::open_default().or_else(|_| SqliteStore::open_in_memory())?;
            let disc = scan_discovery();

            let (resolved_cwd, resolved_task) = match (path, task) {
                (Some(first), Some(second)) => {
                    (Some(lingonberry_core::library::expand_tilde(&first)), Some(second))
                }
                (Some(first), None) => {
                    let p = lingonberry_core::library::expand_tilde(&first);
                    if first == "."
                        || first.starts_with("./")
                        || first.starts_with('/')
                        || first.starts_with('~')
                        || p.exists()
                    {
                        (Some(p), None)
                    } else {
                        (std::env::current_dir().ok(), Some(first))
                    }
                }
                (None, t) => (std::env::current_dir().ok(), t),
            };

            if let Some(target_restore) = restore {
                let res = restore_archived_skill(
                    &target_restore,
                    &cfg,
                    &disc,
                    resolved_cwd.as_deref(),
                    &store,
                )?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&res)?);
                } else {
                    println!(
                        "Restored '{}' -> {}",
                        res.restored.name, res.restored.original_path
                    );
                }
                return Ok(());
            }

            if apply {
                let mut targets = archive;
                if targets.is_empty() && all_stale {
                    let pre = run_check_audit(
                        &cfg,
                        &disc,
                        resolved_cwd.as_deref(),
                        None,
                        stale_days,
                        &store,
                    )
                    .await;
                    targets = pre
                        .findings
                        .into_iter()
                        .filter(|f| f.kind == "stale_unused" || f.kind == "duplicate_trigger")
                        .map(|f| f.name)
                        .collect();
                }
                if targets.is_empty() {
                    anyhow::bail!(
                        "pass --archive <skill-name> (or --all-stale) alongside --apply to archive explicitly approved items"
                    );
                }
                let res = archive_skills_to_cold_vault(
                    &targets,
                    &cfg,
                    &disc,
                    resolved_cwd.as_deref(),
                    &store,
                )?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&res)?);
                } else {
                    println!(
                        "Archived {} item(s) to cold vault ({} skipped).",
                        res.archived.len(),
                        res.skipped.len()
                    );
                    for a in &res.archived {
                        println!("  - {} -> {}", a.name, a.archive_path);
                    }
                    for s in &res.skipped {
                        println!("  ! skipped: {s}");
                    }
                }
                return Ok(());
            }

            let report = run_check_audit(
                &cfg,
                &disc,
                resolved_cwd.as_deref(),
                resolved_task.as_deref(),
                stale_days,
                &store,
            )
            .await;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                print!("{}", format_check_human_summary(&report));
            }
        }
        Commands::Mcp => {
            let cfg = load_config().unwrap_or_default();
            let force_local = std::env::var("LINGONBERRY_MCP_LOCAL").as_deref() == Ok("1");
            if !force_local {
                if let Err(err) = proxy_mcp_stdio_to_daemon(&cfg).await {
                    eprintln!("MCP daemon proxy terminated ({err}); shutting down stdio bridge");
                }
            } else {
                let disc = scan_discovery();
                let store =
                    SqliteStore::open_default().or_else(|_| SqliteStore::open_in_memory())?;
                let state = AppState::new(cfg, disc, store);
                run_mcp_stdio(state).await?;
            }
        }
    }
    Ok(())
}


#[cfg(test)]
mod reference_cli_tests {
    use super::*;

    #[test]
    fn reference_flag_requires_read_only_and_is_repeatable() {
        assert!(Cli::try_parse_from(["lb", "run", "summarize", "--reference-file", "ref.txt"]).is_err());
        let cli = Cli::try_parse_from(["lb", "run", "summarize", "--read-only",
            "--reference-file", "a.txt", "--reference-file", "b.txt"]).unwrap();
        match cli.command {
            Commands::Run { prompt, read_only, reference_files, .. } => {
                assert_eq!(prompt, "summarize");
                assert!(read_only);
                assert_eq!(reference_files, vec![PathBuf::from("a.txt"), PathBuf::from("b.txt")]);
            }
            _ => panic!("expected run"),
        }
    }

    #[test]
    fn fanout_kill_and_inspect_flags_parse_cleanly() {
        let f = Cli::try_parse_from([
            "lb",
            "fanout",
            "task a",
            "task b",
            "--worker",
            "pi:nim",
            "--model",
            "nvidia/nemotron-3-ultra-550b-a55b",
            "--read-only",
        ])
        .unwrap();
        match f.command {
            Commands::Fanout { worker, model, read_only, prompts, .. } => {
                assert_eq!(worker.as_deref(), Some("pi:nim"));
                assert_eq!(model.as_deref(), Some("nvidia/nemotron-3-ultra-550b-a55b"));
                assert!(read_only);
                assert_eq!(prompts.len(), 2);
            }
            _ => panic!("expected fanout"),
        }

        assert!(matches!(
            Cli::try_parse_from(["lb", "kill", "abc123"]).unwrap().command,
            Commands::Kill { .. }
        ));
        assert!(matches!(
            Cli::try_parse_from(["lb", "inspect", "abc123"]).unwrap().command,
            Commands::Inspect { .. }
        ));
    }
}


#[cfg(test)]
mod help_tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn grouped_help_lists_every_command() {
        let help = HELP_COMMANDS;
        for sub in Cli::command().get_subcommands() {
            let n = sub.get_name();
            if n == "help" {
                continue;
            }
            assert!(help.contains(n), "command `{n}` missing from HELP_COMMANDS");
        }
    }
}
