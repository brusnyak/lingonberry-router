use anyhow::Result;
use clap::{Parser, Subcommand};
use lingonberry_core::agents::{
    apply_self_config_targets, build_self_config_plan, route_prompt_with_context,
    shared_http_client,
};
use lingonberry_core::chopper::run_chop_eval;
use lingonberry_core::config::{
    api_token_path, ensure_api_token, ensure_proxy_token, load_config, save_config, validate_config,
    write_default_config,
};
use lingonberry_core::discovery::{
    configure_pi_rust, recommended_pi_install_cmd, scan_discovery, scan_discovery_with_scope,
};
use lingonberry_core::env_scope::{check_workspace_trust, resolve_env_scope, trust_workspace_dir};
use lingonberry_core::graph_builder::{critical_path_analysis, export_dot, export_mermaid};
use lingonberry_core::harness::{build_readiness_report_with_store, ensure_mini_harness};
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
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::Stdio;

#[derive(Parser)]
#[command(name = "lingonberry-core", version, about = "Lingonberry AI Agent Router")]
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
        cwd: Option<String>,
        #[arg(long = "profile")]
        profiles: Vec<String>,
    },
    /// Dispatch one task through the router
    Run {
        prompt: String,
        #[arg(long)]
        worker: Option<String>,
        #[arg(long, env = "ROUTER_CALLER")]
        caller: Option<String>,
        #[arg(long)]
        worktree: bool,
        #[arg(long)]
        live_api: bool,
        /// Model id for pi workers (e.g. nvidia/nemotron-3-ultra-550b-a55b)
        #[arg(long)]
        model: Option<String>,
        /// Verification gate command/preset to run before marking gate_passed (e.g. test, build, gitleaks, or custom cmd)
        #[arg(long)]
        gate: Option<String>,
        /// Approve metered/paid keys or open-ended execution
        #[arg(long)]
        approve: bool,
        /// Enforce read-only / non-mutating intent
        #[arg(long)]
        read_only: bool,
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
    /// Dispatch multiple prompts in parallel across pooled keys/workers
    Fanout {
        prompts: Vec<String>,
        /// Model id for pi workers
        #[arg(long)]
        model: Option<String>,
        #[arg(long, env = "ROUTER_CALLER")]
        caller: Option<String>,
        #[arg(long)]
        gate: Option<String>,
        #[arg(long)]
        worktree: bool,
        #[arg(long)]
        approve: bool,
        #[arg(long)]
        cwd: Option<String>,
        #[arg(long = "profile")]
        profiles: Vec<String>,
    },
    /// Preview or apply native MCP wiring + anti-subagent rules across Claude, Codex, OpenCode
    SelfConfig {
        #[arg(long)]
        apply: bool,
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
    /// Brief(task): skill + recipe + past failure ≤1.5 KB for planning context
    Brief {
        task: String,
    },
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
    /// Run stdio JSON-RPC 2.0 MCP tool server (17 execution, DAG, eval-chop, hermes, vault, prompt, and trust tools)
    Mcp,
}

fn prompt_line(label: &str) -> String {
    print!("{label}");
    let _ = io::stdout().flush();
    let mut buf = String::new();
    let _ = io::stdin().read_line(&mut buf);
    buf.trim().to_string()
}

#[tokio::main]
async fn main() -> Result<()> {
    lingonberry_core::discovery::ensure_tool_path();
    let cli = Cli::parse();
    match cli.command {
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
                        "Wire native MCP tools + anti-subagent rules into Claude/Codex/OpenCode now? [Y/n]: ",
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
                    if yes {
                        let status = std::process::Command::new(prog).args(&args).status();
                        pi_install_note = Some(match status {
                            Ok(s) if s.success() => "pi-rust installed".into(),
                            Ok(s) => format!("pi-rust install exited {:?}", s.code()),
                            Err(e) => format!("pi-rust install error: {e}"),
                        });
                    } else {
                        pi_install_note = Some(format!(
                            "pi-rust missing; run `{prog} {}` or re-run with `lingonberry-core init --yes`",
                            args.join(" ")
                        ));
                    }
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
            let reg = Registry::new(&disc, &cfg);
            let workers = reg.list_workers();
            let readiness = build_readiness_report_with_store(&disc, &cfg, &store);
            let token_ok = api_token_path().exists();
            let trust = cwd_path
                .as_deref()
                .map(|p| check_workspace_trust(p, &store));
            let ok = readiness.daemon_ok && (!strict || readiness.dispatch_ready);
            let needs_keys = workers.is_empty();
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": ok,
                    "daemon_ok": readiness.daemon_ok,
                    "dispatch_ready": readiness.dispatch_ready,
                    "token_ok": token_ok,
                    "needs_keys": needs_keys,
                    "port": cfg.port,
                    "agents": disc.agents.len(),
                    "keys": disc.keys.values().map(Vec::len).sum::<usize>(),
                    "workers": workers.len(),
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
            let reg = Registry::new(&disc, &cfg);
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
            let reg = Registry::new(&disc, &cfg);
            let allow_paid = !cfg.paid_keys_require_approval;
            let receipt = route_prompt_with_context(
                &prompt,
                &phase,
                caller.as_deref(),
                &disc,
                &reg,
                worktree,
                true,
                allow_paid,
                Some(&store),
                cwd_path.as_deref(),
            );
            println!("{}", serde_json::to_string_pretty(&receipt)?);
        }
        Commands::Run {
            prompt,
            worker,
            caller,
            worktree,
            live_api,
            gate,
            approve,
            read_only,
            spec,
            sandbox,
            model,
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
            let state = AppState::new(cfg, disc, store);
            let _ = build_router(state.clone());
            let run = dispatch_run_async(
                state.clone(),
                DispatchOptions {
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
                    gate_cmd: gate,
                    read_only,
                    path_globs: None,
                    sandbox_tier: sandbox,
                    spec_id: spec,
                    parent_run_id: None,
                    cwd,
                    fnox_profiles: profiles,
                    ..Default::default()
                },
            );
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(900);
            while state
                .store
                .get_run(&run.id)
                .map(|r| r.state == RunState::Running || r.state == RunState::Leased)
                .unwrap_or(true)
                && std::time::Instant::now() < deadline
            {
                tokio::time::sleep(std::time::Duration::from_millis(80)).await;
            }
            let final_run = state.store.get_run(&run.id).unwrap_or(run);
            match final_run.state {
                RunState::Done => {
                    if let Some(output) = &final_run.output {
                        print!("{output}");
                    } else {
                        println!("{}", serde_json::to_string_pretty(&final_run)?);
                    }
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
        }
        Commands::Fanout {
            model,
            prompts,
            caller,
            gate,
            worktree,
            approve,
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
            let state = AppState::new(cfg, disc, store);
            let (_group, dispatched) = dispatch_fanout_batch(
                state.clone(),
                FanoutRequest {
                    prompts,
                    caller,
                    model,
                    gate,
                    worktree,
                    allow_keys: true,
                    allow_paid: approve,
                    live_api: Some(true),
                    parent_run_id: None,
                    cwd,
                    fnox_profiles: profiles,
                },
            );
            let ids: Vec<String> = dispatched.into_iter().map(|r| r.id).collect();
            while ids.iter().any(|id| {
                state
                    .store
                    .get_run(id)
                    .map(|r| r.state == RunState::Running || r.state == RunState::Leased)
                    .unwrap_or(false)
            }) {
                tokio::time::sleep(std::time::Duration::from_millis(80)).await;
            }
            let final_runs: Vec<_> = ids.iter().filter_map(|id| state.store.get_run(id)).collect();
            println!("{}", serde_json::to_string_pretty(&final_runs)?);
        }
        Commands::SelfConfig { apply } => {
            let cfg = load_config()?;
            let disc = scan_discovery();
            let mut applied = BTreeSet::new();
            let plan = build_self_config_plan(&disc, &cfg, &applied);
            if apply {
                let all_paths: BTreeSet<String> = plan.targets.iter().map(|t| t.path.clone()).collect();
                for p in apply_self_config_targets(&plan, &all_paths) {
                    applied.insert(p);
                }
            }
            let refreshed = build_self_config_plan(&disc, &cfg, &applied);
            println!("{}", serde_json::to_string_pretty(&refreshed)?);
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
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "ok": true,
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
        Commands::Brief { task } => {
            let cfg = load_config()?;
            let store = SqliteStore::open_default().or_else(|_| SqliteStore::open_in_memory())?;
            if store.count_skills() == 0 {
                let disc = scan_discovery();
                let _ = index_skill_catalog(&cfg, &disc, None, &store);
            }
            let hits = store.search_skills_fts(&task, 5);
            // Past failures: check recent runs for similar prompts.
            let runs = store.list_runs_limited(20);
            let failures: Vec<&lingonberry_core::types::Run> = runs
                .iter()
                .filter(|f| matches!(f.state, lingonberry_core::types::RunState::Failed))
                .take(5)
                .collect();
            let brief = serde_json::json!({
                "task": task,
                "skill": hits.first().map(|e| e.id.clone()).unwrap_or_default(),
                "skill_name": hits.first().map(|e| e.name.clone()).unwrap_or_default(),
                "description": hits.first().map(|e| {
                    let d = e.description.clone();
                    if d.len() > 120 { d[..120].to_string() + "…" } else { d }
                }).unwrap_or_default(),
                "score": hits.first().map(|e| e.score).unwrap_or(0.0),
                "source_kind": hits.first().map(|e| e.source_kind.clone()).unwrap_or_default(),
                "invocation": hits.first().map(|e| format!("skills read {} --max-bytes 800", e.name)).unwrap_or_default(),
                "gate": "read-only (no model call)",
                "recent_failures": failures.iter().take(3).map(|f| {
                    let err = f.error.as_deref().unwrap_or("");
                    let err = if err.len() > 80 { &err[..80] } else { err };
                    serde_json::json!({
                        "run_id": f.id,
                        "worker": f.worker,
                        "error": err,
                        "elapsed_ms": f.elapsed_ms,
                    })
                }).collect::<Vec<_>>(),
            });
            let brief_str = serde_json::to_string_pretty(&brief)?;
            if brief_str.len() > 1500 {
                eprintln!("brief exceeds 1.5 KB ({} bytes)", brief_str.len());
                std::process::exit(1);
            }
            println!("{}", brief_str);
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
        Commands::Mcp => {
            let cfg = load_config().unwrap_or_default();
            let force_local = std::env::var("LINGONBERRY_MCP_LOCAL").as_deref() == Ok("1");
            if !force_local && ensure_daemon_running_for_mcp(&cfg).await {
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

async fn ensure_daemon_running_for_mcp(cfg: &lingonberry_core::config::Config) -> bool {
    let client = shared_http_client();
    let health_url = format!("http://127.0.0.1:{}/health", cfg.port);
    let check_alive = || async {
        tokio::time::timeout(
            std::time::Duration::from_millis(400),
            client.get(&health_url).send(),
        )
        .await
        .ok()
        .and_then(|r| r.ok())
        .map(|resp| resp.status().is_success())
        .unwrap_or(false)
    };

    if check_alive().await {
        return true;
    }

    if let Ok(exe) = std::env::current_exe() {
        let addr = format!("127.0.0.1:{}", cfg.port);
        if std::process::Command::new(exe)
            .args(["serve", &addr])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
        {
            for _ in 0..20 {
                tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                if check_alive().await {
                    return true;
                }
            }
        }
    }
    false
}

