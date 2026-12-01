use crate::agents::{
    apply_self_config_targets, build_self_config_plan, route_prompt_with_context,
    shared_http_client,
};
use crate::chopper::{chop_prompt_structurally, run_chop_eval};
use crate::config::{ensure_api_token, Config, ExecutionMode};
use crate::discovery::scan_discovery_with_scope;
use crate::env_scope::{check_workspace_trust, resolve_env_scope};
use crate::graph_builder::{critical_path_analysis, export_dot, export_mermaid};
use crate::hermes::build_hermes_summary;
use crate::library::{index_skill_catalog, list_prompts, read_cold_skill, render_prompt_template};
use crate::registry::Registry;
use crate::server::{
    create_and_save_graph, dispatch_fanout_batch, dispatch_run_async, start_graph_execution,
    AppState, DispatchOptions, FanoutRequest,
};
use crate::types::{CognitiveMode, GraphEdge, GraphNode, GraphNodeKind, RunState};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

pub fn mcp_tools_catalog() -> Value {
    json!({
        "tools": [
            {
                "name": "lingonberry_route",
                "description": "Compute a dry-run constraint-checked routing receipt (capability score, headroom, exclusions) without executing any model.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "prompt": { "type": "string" },
                        "phase": { "type": "string", "default": "plan" },
                        "caller": { "type": "string" },
                        "worktree": { "type": "boolean", "default": false },
                        "approve": { "type": "boolean", "default": false },
                        "cwd": { "type": "string" },
                        "fnox_profiles": { "type": "array", "items": { "type": "string" } }
                    },
                    "required": ["prompt"]
                }
            },
            {
                "name": "lingonberry_run",
                "description": "Execute a single coding/audit task through Lingonberry Router with pooled API keys, verification gate, and optional git worktree isolation.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "prompt": { "type": "string" },
                        "worker": { "type": "string" },
                        "model": { "type": "string" },
                        "caller": { "type": "string" },
                        "gate": { "type": "string" },
                        "worktree": { "type": "boolean", "default": false },
                        "read_only": { "type": "boolean", "default": false },
                        "approve": { "type": "boolean", "default": false },
                        "live_api": { "type": "boolean" },
                        "cwd": { "type": "string" },
                        "fnox_profiles": { "type": "array", "items": { "type": "string" } },
                        "wait_ms": { "type": "integer", "default": 15000 }
                    },
                    "required": ["prompt"]
                }
            },
            {
                "name": "lingonberry_fanout",
                "description": "Dispatch multiple independent prompts concurrently across the pooled key/worker pool. Always prefer this over internal subagent calls when >=2 parallel tasks exist.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "prompts": { "type": "array", "items": { "type": "string" } },
                        "prompt": { "type": "string", "description": "Single prompt auto-split into 3 non-overlapping branches if prompts array is omitted" },
                        "model": { "type": "string" },
                        "caller": { "type": "string" },
                        "gate": { "type": "string" },
                        "worktree": { "type": "boolean", "default": false },
                        "approve": { "type": "boolean", "default": false },
                        "live_api": { "type": "boolean" },
                        "cwd": { "type": "string" },
                        "fnox_profiles": { "type": "array", "items": { "type": "string" } },
                        "wait_ms": { "type": "integer", "default": 15000 }
                    }
                }
            },
            {
                "name": "lingonberry_graph_create",
                "description": "Create and validate a cyclic-safe GraphBuilder orchestration DAG with Agent, Gate, HumanCheckpoint, and NestedGraph nodes.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "name": { "type": "string" },
                        "description": { "type": "string" },
                        "nodes": { "type": "array", "items": { "type": "object" } },
                        "edges": { "type": "array", "items": { "type": "object" } },
                        "max_global_iterations": { "type": "integer", "default": 12 }
                    },
                    "required": ["name", "nodes", "edges"]
                }
            },
            {
                "name": "lingonberry_graph_run",
                "description": "Execute a GraphBuilder DAG by id (or resume a WaitingHuman checkpoint if execution_id/action is passed).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "graph_id": { "type": "string" },
                        "execution_id": { "type": "string" },
                        "action": { "type": "string", "description": "Optional checkpoint action: approve | reject" },
                        "note": { "type": "string" },
                        "wait_ms": { "type": "integer", "default": 5000 }
                    },
                    "required": ["graph_id"]
                }
            },
            {
                "name": "lingonberry_graph_status",
                "description": "Inspect GraphBuilder DAG spec and all execution wave statuses, node outputs, and pending human checkpoints.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "graph_id": { "type": "string" }
                    },
                    "required": ["graph_id"]
                }
            },
            {
                "name": "lingonberry_discover",
                "description": "List discovered CLI agents, provider key slot names (never values), and skill vaults scoped to optional trusted cwd/fnox_profiles.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "cwd": { "type": "string" },
                        "fnox_profiles": { "type": "array", "items": { "type": "string" } }
                    }
                }
            },
            {
                "name": "lingonberry_snapshot",
                "description": "Return live router snapshot: workers, RPM headroom, cron jobs, readiness, trusted workspaces, cold skill count, and recent sessions.",
                "inputSchema": { "type": "object", "properties": {} }
            },
            {
                "name": "lingonberry_self_config",
                "description": "Inspect or apply native MCP server wiring and global anti-subagent rules across Claude, Codex, OpenCode, and shared skills.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "apply": { "type": "boolean", "default": false }
                    }
                }
            },
            {
                "name": "lingonberry_skills_search",
                "description": "Lazy FTS5/BM25 search over cold/uninstalled skill vaults and mini-harness skills. Returns compact metadata summaries only (~60 tokens each) so context stays unbloated.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "limit": { "type": "integer", "default": 10 },
                        "reindex": { "type": "boolean", "default": false },
                        "cwd": { "type": "string" }
                    },
                    "required": ["query"]
                }
            },
            {
                "name": "lingonberry_skills_read",
                "description": "On-demand full body read for one specific skill id or name returned by lingonberry_skills_search.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "skill": { "type": "string" },
                        "max_bytes": { "type": "integer", "default": 12000 }
                    },
                    "required": ["skill"]
                }
            },
            {
                "name": "lingonberry_prompts_list",
                "description": "List curated and user/workspace prompt templates (architecture, fanout audit, debugging, security, skills distillation).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "category": { "type": "string" },
                        "query": { "type": "string" },
                        "cwd": { "type": "string" }
                    }
                }
            },
            {
                "name": "lingonberry_prompts_render",
                "description": "Render a prompt template by id with {{variable}} substitution and return recommended gate + required capabilities.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "id": { "type": "string" },
                        "variables": { "type": "object" },
                        "cwd": { "type": "string" }
                    },
                    "required": ["id"]
                }
            },
            {
                "name": "lingonberry_trust_status",
                "description": "Check cryptographic workspace trust status (fnox.toml / .env SHA-256 verification and active fnox profiles) without leaking secrets.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "cwd": { "type": "string" }
                    }
                }
            },
            {
                "name": "lingonberry_eval_chop",
                "description": "Run the 20-prompt empirical benchmark comparing SingleShot, Structural disjoint-glob DAG chopping, and LlmDagPlanner on zero-overlap, critical-path makespan, and planner token overhead.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "live_api": { "type": "boolean", "default": false }
                    }
                }
            },
            {
                "name": "lingonberry_hermes_status",
                "description": "Inspect Hermes-style self-improving learning summary: SQLite FTS5 session recall count, outcome-weighted routing priors, stalled runs broken, and pending skill/steering patch proposals.",
                "inputSchema": { "type": "object", "properties": {} }
            },
            {
                "name": "lingonberry_graph_export",
                "description": "Export a GraphSpec as Mermaid flowchart or Graphviz DOT syntax along with two-pass CPM critical-path timing and float slack metrics.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "graph_id": { "type": "string" },
                        "format": { "type": "string", "default": "mermaid", "description": "mermaid | dot" }
                    },
                    "required": ["graph_id"]
                }
            }
        ]
    })
}

fn string_vec(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .filter(|s| !s.trim().is_empty())
                .collect()
        })
        .unwrap_or_default()
}

pub async fn handle_mcp_request(req: &Value, state: &AppState) -> Value {
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req["method"].as_str().unwrap_or("");

    let result = match method {
        "initialize" => json!({
            "protocolVersion": "2024-11-05",
            "serverInfo": { "name": "lingonberry-core", "version": env!("CARGO_PKG_VERSION") },
            "capabilities": { "tools": {} }
        }),
        "tools/list" => mcp_tools_catalog(),
        "tools/call" => {
            let tool_name = req["params"]["name"].as_str().unwrap_or("");
            let args = &req["params"]["arguments"];
            let payload = call_mcp_tool(tool_name, args, state).await;
            json!({
                "content": [{
                    "type": "text",
                    "text": serde_json::to_string_pretty(&payload).unwrap_or_default()
                }]
            })
        }
        _ => json!({ "ok": true }),
    };

    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

async fn wait_for_runs(state: &AppState, run_ids: &[String], wait_ms: u64) -> Vec<crate::types::Run> {
    let cap_ms = wait_ms.min(120_000);
    if cap_ms > 0 {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(cap_ms);
        while std::time::Instant::now() < deadline {
            let still_active = run_ids.iter().any(|rid| {
                state
                    .store
                    .get_run(rid)
                    .map(|r| r.state == RunState::Running || r.state == RunState::Leased)
                    .unwrap_or(false)
            });
            if !still_active {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        }
    }
    run_ids
        .iter()
        .filter_map(|rid| state.store.get_run(rid))
        .collect()
}

async fn call_mcp_tool(tool_name: &str, args: &Value, state: &AppState) -> Value {
    let cfg = state.config.lock().unwrap().clone();
    match tool_name {
        "lingonberry_route" => {
            let prompt = args["prompt"].as_str().unwrap_or("health check");
            let phase = args["phase"].as_str().unwrap_or("plan");
            let caller = args["caller"].as_str();
            let worktree = args["worktree"].as_bool().unwrap_or(false);
            let allow_paid = args["approve"].as_bool().unwrap_or(false) || !cfg.paid_keys_require_approval;
            let cwd_path = args["cwd"].as_str().map(PathBuf::from);
            let profiles = string_vec(&args["fnox_profiles"]);
            let scope = resolve_env_scope(cwd_path.as_deref(), &profiles, None, &[], &cfg, &state.store);
            let disc = if scope.trusted && (cwd_path.is_some() || !profiles.is_empty()) {
                scan_discovery_with_scope(Some(&scope))
            } else {
                state.discovery.lock().unwrap().clone()
            };
            let reg = Registry::new(&disc, &cfg);
            let receipt = route_prompt_with_context(
                prompt,
                phase,
                caller,
                &disc,
                &reg,
                worktree,
                true,
                allow_paid,
                Some(&state.store),
                cwd_path.as_deref(),
            );
            let _ = state.store.insert_receipt(&receipt);
            serde_json::to_value(receipt).unwrap_or_default()
        }
        "lingonberry_run" => {
            let prompt = args["prompt"].as_str().unwrap_or("").to_string();
            if prompt.trim().is_empty() {
                return json!({ "ok": false, "error": "prompt is required" });
            }
            let model_override = args["model"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let live_api = args["live_api"]
                .as_bool()
                .unwrap_or(state.execution == ExecutionMode::Live);
            let run = dispatch_run_async(
                state.clone(),
                DispatchOptions {
                    prompt,
                    caller: args["caller"].as_str().map(str::to_string).or_else(|| Some(crate::server::derive_caller_from_parent())),
                    worker_id: args["worker"].as_str().map(str::to_string),
                    model_override,
                    phase: "execute".into(),
                    use_worktree: args["worktree"].as_bool().unwrap_or(false),
                    simulate_fault: None,
                    live_api,
                    fanout_group: None,
                    allow_keys: true,
                    allow_paid: args["approve"].as_bool().unwrap_or(false),
                    gate_cmd: args["gate"].as_str().map(str::to_string),
                    read_only: args["read_only"].as_bool().unwrap_or(false),
                    cwd: args["cwd"].as_str().map(str::to_string),
                    fnox_profiles: string_vec(&args["fnox_profiles"]),
                    ..Default::default()
                },
            );
            let wait_ms = args["wait_ms"].as_u64().unwrap_or(15_000);
            let final_run = wait_for_runs(state, &[run.id.clone()], wait_ms)
                .await
                .into_iter()
                .next()
                .unwrap_or(run);
            json!({ "ok": true, "run": final_run })
        }
        "lingonberry_fanout" => {
            let single = args["prompt"].as_str().map(str::to_string);
            let mut prompts = string_vec(&args["prompts"]);
            if prompts.is_empty() {
                if let Some(base) = single.filter(|s| !s.trim().is_empty()) {
                    if let Some(dag) = chop_prompt_structurally(&base, 4) {
                        let branches: Vec<String> = dag
                            .nodes
                            .into_iter()
                            .filter(|n| {
                                matches!(n.kind, GraphNodeKind::Agent)
                                    && n.cognitive_mode == Some(CognitiveMode::Execute)
                            })
                            .filter_map(|n| n.prompt)
                            .collect();
                        if branches.len() >= 2 {
                            prompts = branches;
                        }
                    }
                    if prompts.is_empty() {
                        prompts = vec![
                            format!("[Branch 1/3 · Architecture] {base}"),
                            format!("[Branch 2/3 · Tests & Gate] {base}"),
                            format!("[Branch 3/3 · Security] {base}"),
                        ];
                    }
                }
            }
            if prompts.is_empty() {
                return json!({ "ok": false, "error": "prompts array or prompt string required" });
            }
            let model = args["model"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let (group, initial_runs) = dispatch_fanout_batch(
                state.clone(),
                FanoutRequest {
                    prompts,
                    caller: args["caller"].as_str().map(str::to_string).or_else(|| Some(crate::server::derive_caller_from_parent())),
                    model,
                    gate: args["gate"].as_str().map(str::to_string),
                    worktree: args["worktree"].as_bool().unwrap_or(false),
                    allow_keys: true,
                    allow_paid: args["approve"].as_bool().unwrap_or(false),
                    live_api: args["live_api"].as_bool(),
                    parent_run_id: None,
                    cwd: args["cwd"].as_str().map(str::to_string),
                    fnox_profiles: string_vec(&args["fnox_profiles"]),
                },
            );
            let wait_ms = args["wait_ms"].as_u64().unwrap_or(15_000);
            let ids: Vec<String> = initial_runs.iter().map(|r| r.id.clone()).collect();
            let runs = wait_for_runs(state, &ids, wait_ms).await;
            json!({ "ok": true, "fanout_group": group, "runs": runs })
        }
        "lingonberry_graph_create" => {
            let name = args["name"].as_str().unwrap_or("").to_string();
            let description = args["description"].as_str().unwrap_or("").to_string();
            let nodes: Vec<GraphNode> = match serde_json::from_value(args["nodes"].clone()) {
                Ok(n) => n,
                Err(e) => return json!({ "ok": false, "error": format!("invalid nodes: {e}") }),
            };
            let edges: Vec<GraphEdge> = match serde_json::from_value(args["edges"].clone()) {
                Ok(e) => e,
                Err(e) => return json!({ "ok": false, "error": format!("invalid edges: {e}") }),
            };
            let max_iters = args["max_global_iterations"].as_u64().map(|v| v as usize);
            match create_and_save_graph(state, name, description, nodes, edges, max_iters) {
                Ok(graph) => json!({ "ok": true, "graph": graph }),
                Err(e) => json!({ "ok": false, "error": format!("{e}") }),
            }
        }
        "lingonberry_graph_run" => {
            let graph_id = args["graph_id"].as_str().unwrap_or("");
            if graph_id.is_empty() {
                return json!({ "ok": false, "error": "graph_id is required" });
            }
            let exec = if args.get("action").and_then(|v| v.as_str()).is_some() {
                let body = crate::server::GraphResumeBody {
                    execution_id: args["execution_id"].as_str().map(str::to_string),
                    action: args["action"].as_str().map(str::to_string),
                    note: args["note"].as_str().map(str::to_string),
                };
                match crate::server::resume_graph_execution(state.clone(), graph_id, body) {
                    Some(e) => e,
                    None => return json!({ "ok": false, "error": "graph or checkpoint execution not found" }),
                }
            } else {
                match start_graph_execution(state.clone(), graph_id) {
                    Some(Ok(e)) => e,
                    Some(Err(e)) => return json!({ "ok": false, "error": format!("{e}") }),
                    None => return json!({ "ok": false, "error": format!("graph '{graph_id}' not found") }),
                }
            };
            let wait_ms = args["wait_ms"].as_u64().unwrap_or(5_000).min(60_000);
            if wait_ms > 0 {
                let deadline = std::time::Instant::now() + std::time::Duration::from_millis(wait_ms);
                while std::time::Instant::now() < deadline {
                    if let Some(latest) = state.store.get_graph_execution(&exec.execution_id) {
                        if !matches!(latest.status, crate::types::GraphExecutionStatus::Running) {
                            return json!({ "ok": true, "execution": latest });
                        }
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
            }
            let latest = state
                .store
                .get_graph_execution(&exec.execution_id)
                .unwrap_or(exec);
            json!({ "ok": true, "execution": latest })
        }
        "lingonberry_graph_status" => {
            let graph_id = args["graph_id"].as_str().unwrap_or("");
            let Some(graph) = state.store.get_graph(graph_id) else {
                return json!({ "ok": false, "error": format!("graph '{graph_id}' not found") });
            };
            let executions = state.store.list_graph_executions(Some(graph_id));
            json!({ "ok": true, "graph": graph, "executions": executions })
        }
        "lingonberry_discover" => {
            let cwd_path = args["cwd"].as_str().map(PathBuf::from);
            let profiles = string_vec(&args["fnox_profiles"]);
            let scope = resolve_env_scope(cwd_path.as_deref(), &profiles, None, &[], &cfg, &state.store);
            let disc = if scope.trusted && (cwd_path.is_some() || !profiles.is_empty()) {
                scan_discovery_with_scope(Some(&scope))
            } else {
                state.discovery.lock().unwrap().clone()
            };
            let reg = Registry::new(&disc, &cfg);
            json!({
                "scope": scope,
                "discovery": disc,
                "workers": reg.list_workers(),
            })
        }
        "lingonberry_snapshot" => serde_json::to_value(state.build_snapshot()).unwrap_or_default(),
        "lingonberry_self_config" => {
            let disc = state.discovery.lock().unwrap().clone();
            let mut applied = state.applied_targets.lock().unwrap().clone();
            let plan = build_self_config_plan(&disc, &cfg, &applied);
            if args["apply"].as_bool().unwrap_or(false) {
                let all_paths: BTreeSet<String> = plan.targets.iter().map(|t| t.path.clone()).collect();
                for path in apply_self_config_targets(&plan, &all_paths) {
                    applied.insert(path);
                }
                *state.applied_targets.lock().unwrap() = applied.clone();
                return serde_json::to_value(build_self_config_plan(&disc, &cfg, &applied))
                    .unwrap_or_default();
            }
            serde_json::to_value(plan).unwrap_or_default()
        }
        "lingonberry_skills_search" => {
            let query = args["query"].as_str().unwrap_or("");
            let limit = args["limit"].as_u64().unwrap_or(10).clamp(1, 50) as usize;
            if args["reindex"].as_bool().unwrap_or(false) {
                let disc = state.discovery.lock().unwrap().clone();
                let cwd_path = args["cwd"].as_str().map(PathBuf::from).filter(|p| {
                    check_workspace_trust(p, &state.store).trusted
                });
                let _ = index_skill_catalog(&cfg, &disc, cwd_path.as_deref(), &state.store);
            }
            let hits = state.store.search_skills_fts(query, limit);
            json!({
                "query": query,
                "total_indexed": state.store.count_skills(),
                "results": hits,
            })
        }
        "lingonberry_skills_read" => {
            let skill = args["skill"].as_str().unwrap_or("");
            let max_bytes = args["max_bytes"].as_u64().unwrap_or(12_000) as usize;
            match read_cold_skill(&state.store, skill, max_bytes) {
                Some(doc) => json!({ "ok": true, "document": doc }),
                None => json!({ "ok": false, "error": format!("skill '{skill}' not found") }),
            }
        }
        "lingonberry_prompts_list" => {
            let cwd_path = args["cwd"].as_str().map(PathBuf::from).filter(|p| {
                check_workspace_trust(p, &state.store).trusted
            });
            let category = args["category"].as_str();
            let query = args["query"].as_str();
            let prompts = list_prompts(&cfg, cwd_path.as_deref(), category, query);
            json!({ "prompts": prompts })
        }
        "lingonberry_prompts_render" => {
            let id = args["id"].as_str().unwrap_or("");
            let cwd_path = args["cwd"].as_str().map(PathBuf::from).filter(|p| {
                check_workspace_trust(p, &state.store).trusted
            });
            let mut vars: BTreeMap<String, String> = BTreeMap::new();
            if let Some(obj) = args["variables"].as_object() {
                for (k, v) in obj {
                    if let Some(s) = v.as_str() {
                        vars.insert(k.clone(), s.to_string());
                    } else if !v.is_null() {
                        vars.insert(k.clone(), v.to_string());
                    }
                }
            }
            match render_prompt_template(id, &vars, &cfg, cwd_path.as_deref()) {
                Some(rendered) => json!({ "ok": true, "rendered": rendered }),
                None => json!({ "ok": false, "error": format!("prompt '{id}' not found") }),
            }
        }
        "lingonberry_trust_status" => {
            let cwd = args["cwd"]
                .as_str()
                .map(PathBuf::from)
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            let trust = check_workspace_trust(&cwd, &state.store);
            let scope = resolve_env_scope(Some(&cwd), &[], None, &[], &cfg, &state.store);
            json!({
                "trust": trust,
                "scope": scope,
                "trusted_workspaces": state.store.list_trusted_workspaces(),
            })
        }
        "lingonberry_eval_chop" => {
            let live_api = args["live_api"].as_bool().unwrap_or(false);
            let report = run_chop_eval(live_api);
            serde_json::to_value(report).unwrap_or_default()
        }
        "lingonberry_hermes_status" => {
            let summary = build_hermes_summary(&state.store, &cfg);
            let proposals = state.store.list_patch_proposals();
            json!({
                "ok": true,
                "summary": summary,
                "proposals": proposals,
            })
        }
        "lingonberry_graph_export" => {
            let graph_id = args["graph_id"].as_str().unwrap_or("");
            let Some(graph) = state.store.get_graph(graph_id) else {
                return json!({ "ok": false, "error": format!("graph '{graph_id}' not found") });
            };
            let fmt = args["format"]
                .as_str()
                .unwrap_or("mermaid")
                .to_ascii_lowercase();
            let content = if fmt == "dot" || fmt == "graphviz" {
                export_dot(&graph)
            } else {
                export_mermaid(&graph)
            };
            let critical_path = critical_path_analysis(&graph);
            json!({
                "ok": true,
                "graph_id": graph.id,
                "format": fmt,
                "content": content,
                "critical_path": critical_path,
            })
        }
        other => json!({ "ok": false, "error": format!("unknown tool: {other}") }),
    }
}

pub async fn run_mcp_stdio(state: AppState) -> anyhow::Result<()> {
    let stdin = BufReader::new(tokio::io::stdin());
    let mut lines = stdin.lines();
    let mut stdout = tokio::io::stdout();

    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if req.get("id").is_none() {
            continue;
        }
        let resp = handle_mcp_request(&req, &state).await;
        let serialized = format!("{resp}\n");
        stdout.write_all(serialized.as_bytes()).await?;
        stdout.flush().await?;
    }
    Ok(())
}

/// Thin stdio-to-daemon JSON-RPC 2.0 proxy so Claude/Codex/OpenCode MCP sessions do not
/// duplicate `AppState`, SQLite connections, `sysinfo`, or discovery caches in RAM.
pub async fn proxy_mcp_stdio_to_daemon(cfg: &Config) -> anyhow::Result<()> {
    let token = ensure_api_token()?;
    let url = format!("http://127.0.0.1:{}/api/mcp", cfg.port);
    let client = shared_http_client();
    let stdin = BufReader::new(tokio::io::stdin());
    let mut lines = stdin.lines();
    let mut stdout = tokio::io::stdout();

    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if req.get("id").is_none() {
            continue;
        }
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let resp_val = match client
            .post(&url)
            .bearer_auth(&token)
            .json(&req)
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => resp.json::<Value>().await.unwrap_or_else(|e| {
                json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32000, "message": format!("Invalid daemon MCP JSON: {e}") }
                })
            }),
            Ok(resp) => {
                let code = resp.status().as_u16();
                let txt = resp.text().await.unwrap_or_default();
                json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32000, "message": format!("Daemon HTTP {code}: {txt}") }
                })
            }
            Err(e) => {
                json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32000, "message": format!("Daemon MCP proxy error: {e}") }
                })
            }
        };
        let serialized = format!("{resp_val}\n");
        stdout.write_all(serialized.as_bytes()).await?;
        stdout.flush().await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::storage::SqliteStore;
    use crate::types::DiscoveryData;

    fn test_mcp_state() -> AppState {
        let store = SqliteStore::open_in_memory().unwrap();
        let mut keys = BTreeMap::new();
        keys.insert("nim".into(), vec!["NIM_1".into(), "NIM_2".into()]);
        let disc = DiscoveryData {
            agents: vec![],
            keys,
            providers: BTreeMap::new(),
            library_dirs: vec![],
            ssh_hosts: vec![],
            git_projects: vec![],
            browsers: vec![],
            stores: vec![],
            keychain_slots: vec![],
        };
        AppState::new(Config::default(), disc, store)
    }

    #[tokio::test]
    async fn mcp_lists_all_17_tools_and_initializes() {
        let st = test_mcp_state();
        let init = handle_mcp_request(
            &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" }),
            &st,
        )
        .await;
        assert_eq!(init["result"]["protocolVersion"], "2024-11-05");

        let list = handle_mcp_request(
            &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
            &st,
        )
        .await;
        let tools = list["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 17);
        assert!(tools.iter().any(|t| t["name"] == "lingonberry_fanout"));
        assert!(tools.iter().any(|t| t["name"] == "lingonberry_skills_search"));
        assert!(tools.iter().any(|t| t["name"] == "lingonberry_prompts_render"));
        assert!(tools.iter().any(|t| t["name"] == "lingonberry_trust_status"));
        assert!(tools.iter().any(|t| t["name"] == "lingonberry_eval_chop"));
        assert!(tools.iter().any(|t| t["name"] == "lingonberry_hermes_status"));
        assert!(tools.iter().any(|t| t["name"] == "lingonberry_graph_export"));
    }

    #[tokio::test]
    async fn mcp_prompts_skills_fanout_and_graph_tools_execute() {
        let st = test_mcp_state();

        let rendered_resp = handle_mcp_request(
            &json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "lingonberry_prompts_render",
                    "arguments": { "id": "parallel-fanout-audit", "variables": { "target": "core/src/mcp.rs" } }
                }
            }),
            &st,
        )
        .await;
        let rendered_txt = rendered_resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(rendered_txt.contains("core/src/mcp.rs"));

        let fan_resp = handle_mcp_request(
            &json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": {
                    "name": "lingonberry_fanout",
                    "arguments": { "prompts": ["check alpha", "check beta"], "wait_ms": 2000 }
                }
            }),
            &st,
        )
        .await;
        let fan_payload: Value =
            serde_json::from_str(fan_resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(fan_payload["ok"], true);
        assert_eq!(fan_payload["runs"].as_array().unwrap().len(), 2);

        let g_resp = handle_mcp_request(
            &json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": {
                    "name": "lingonberry_graph_create",
                    "arguments": {
                        "name": "MCP Smoke DAG",
                        "description": "single gate",
                        "nodes": [{ "id": "g1", "label": "No-op Gate", "kind": "gate", "gate_cmd": "none" }],
                        "edges": []
                    }
                }
            }),
            &st,
        )
        .await;
        let g_payload: Value =
            serde_json::from_str(g_resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(g_payload["ok"], true);
        let gid = g_payload["graph"]["id"].as_str().unwrap().to_string();

        let export_resp = handle_mcp_request(
            &json!({
                "jsonrpc": "2.0",
                "id": 6,
                "method": "tools/call",
                "params": {
                    "name": "lingonberry_graph_export",
                    "arguments": { "graph_id": gid, "format": "mermaid" }
                }
            }),
            &st,
        )
        .await;
        let exp_payload: Value =
            serde_json::from_str(export_resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(exp_payload["ok"], true);
        assert!(exp_payload["content"].as_str().unwrap().contains("flowchart"));

        let eval_resp = handle_mcp_request(
            &json!({
                "jsonrpc": "2.0",
                "id": 7,
                "method": "tools/call",
                "params": {
                    "name": "lingonberry_eval_chop",
                    "arguments": { "live_api": false }
                }
            }),
            &st,
        )
        .await;
        let eval_payload: Value =
            serde_json::from_str(eval_resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(eval_payload["single_shot"]["prompts_evaluated"], 20);
        assert_eq!(eval_payload["structural"]["path_lease_overlap_rate"], 0.0);

        let hermes_resp = handle_mcp_request(
            &json!({
                "jsonrpc": "2.0",
                "id": 8,
                "method": "tools/call",
                "params": {
                    "name": "lingonberry_hermes_status",
                    "arguments": {}
                }
            }),
            &st,
        )
        .await;
        let hermes_payload: Value =
            serde_json::from_str(hermes_resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(hermes_payload["ok"], true);
    }
}
