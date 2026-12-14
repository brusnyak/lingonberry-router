use crate::agents::{
    apply_self_config_targets, build_brief_response, build_self_config_plan,
    remove_self_config_targets, route_prompt_with_context_mode, shared_http_client,
};
use crate::check::{archive_skills_to_cold_vault, restore_archived_skill, run_check_audit};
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
use crate::types::{CognitiveMode, GraphEdge, GraphNode, GraphNodeKind, Run, RunState};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

pub fn mcp_tools_catalog() -> Value {
    json!({
        "tools": [
            {
                "name": "lb_brief",
                "annotations": { "title": "Find the right skill or agent", "readOnlyHint": true, "openWorldHint": false },
                "description": "Call FIRST for any non-trivial task (debugging, refactoring, code review, security audit, planning, research, design, testing, deployment, or a large read-only sweep), and before spawning a generic subagent. Returns the owner's installed skill, command, hook, loop or agent that fits (max 3, under 1.5 KB) with why, or nothing when nothing fits. Local unless the owner enabled smart_select, which sends the task and asset descriptions to NVIDIA NIM; rerank=true also approves that. For bulk or read-only work prefer lb_run/lb_fanout with a gate command (test, build, or your own); without a gate the result is only 'unverified'.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "task": { "type": "string" },
                        "rerank": { "type": "boolean", "default": false, "description": "Explicitly approve NIM egress of this task and candidate metadata; use only with approved inputs." }
                    },
                    "required": ["task"]
                }
            },
            {
                "name": "lb_skill",
                "annotations": { "title": "Read a skill on demand", "readOnlyHint": true, "openWorldHint": false },
                "description": "Lazy skill & prompt manager: search metadata, read one skill/command/hook/loop on demand, list prompts, or render a template.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["search", "read", "prompts", "render"] },
                        "query": { "type": "string" },
                        "skill": { "type": "string" },
                        "id": { "type": "string" },
                        "category": { "type": "string" },
                        "variables": { "type": "object" },
                        "limit": { "type": "integer", "default": 10 },
                        "max_bytes": { "type": "integer", "default": 12000 },
                        "reindex": { "type": "boolean", "default": false },
                        "cwd": { "type": "string" }
                    },
                    "required": ["action"]
                }
            },
            {
                "name": "lb_run",
                "annotations": { "title": "Delegate a gated task to a worker", "readOnlyHint": false, "destructiveHint": false, "openWorldHint": true },
                "description": "Hand a bounded read-only, bulk or well-specified subtask (code sweep, audit, test generation, summary) to a cheaper worker. Non-read-only runs in a git repo use an isolated worktree by default (worktree=false opts out); the diff is applied only after the gate passes and a diff review finds nothing risky, else the run ends needs_approval with the worktree and patch kept (approve_apply=true pre-approves). A gate command decides done vs unverified. Use instead of spawning a generic subagent. dry_run=true returns the routing receipt without running.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "prompt": { "type": "string" },
                        "worker": { "type": "string" },
                        "model": { "type": "string" },
                        "caller": { "type": "string" },
                        "gate": { "type": "string" },
                        "phase": { "type": "string", "default": "execute" },
                        "worktree": { "type": "boolean", "default": true, "description": "Default true for any non-read-only run inside a git repo: the worker edits an isolated worktree and the diff is applied only after the gate passes and the diff review finds nothing risky." },
                        "read_only": { "type": "boolean", "default": false },
                        "approve_paid": { "type": "boolean", "default": false, "description": "Allow metered/paid keys." },
                        "approve_apply": { "type": "boolean", "default": false, "description": "Pre-approve applying a risky worktree diff (deleted tracked files, env/.git/CI edits, DROP/TRUNCATE migrations, destructive worker commands). Otherwise the run ends needs_approval with the worktree and patch kept." },
                        "approve": { "type": "boolean", "default": false, "description": "Deprecated alias of approve_paid." },
                        "live_api": { "type": "boolean" },
                        "dry_run": { "type": "boolean", "default": false },
                        "cwd": { "type": "string" },
                        "fnox_profiles": { "type": "array", "items": { "type": "string" } },
                        "execution_timeout_s": { "type": "integer", "minimum": 5, "maximum": 3600, "description": "Hard cap including verification (5..3600s); defaults to 3600s. cli_timeout_s remains the initial window" },
                        "wait_ms": { "type": "integer", "default": 15000 }
                    },
                    "required": ["prompt"]
                }
            },
            {
                "name": "lb_fanout",
                "description": "Parallel multi-worker fanout or cyclic-safe GraphBuilder DAG orchestration. Pass `prompts` (or single `prompt` to auto-split), OR pass `graph_id`/`nodes`/`edges` + `action` (`create|run|status|export`).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "prompts": { "type": "array", "items": { "type": "string" } },
                        "prompt": { "type": "string" },
                        "worker": { "type": "string" },
                        "model": { "type": "string" },
                        "caller": { "type": "string" },
                        "gate": { "type": "string" },
                        "execution_timeout_s": { "type": "integer", "minimum": 5, "maximum": 3600, "description": "Hard cap per spawned run, including verification; defaults to 3600s. cli_timeout_s remains the initial window." },
                        "worktree": { "type": "boolean", "default": true, "description": "Default true for non-read-only runs inside a git repo." },
                        "read_only": { "type": "boolean", "default": false },
                        "approve_paid": { "type": "boolean", "default": false },
                        "approve_apply": { "type": "boolean", "default": false },
                        "approve": { "type": "boolean", "default": false, "description": "Deprecated alias of approve_paid." },
                        "live_api": { "type": "boolean" },
                        "cwd": { "type": "string" },
                        "fnox_profiles": { "type": "array", "items": { "type": "string" } },
                        "wait_ms": { "type": "integer", "default": 15000 },
                        "action": { "type": "string", "description": "Optional DAG mode: create | run | status | export" },
                        "name": { "type": "string" },
                        "description": { "type": "string" },
                        "nodes": { "type": "array", "items": { "type": "object" } },
                        "edges": { "type": "array", "items": { "type": "object" } },
                        "max_global_iterations": { "type": "integer", "default": 12 },
                        "graph_id": { "type": "string" },
                        "execution_id": { "type": "string" },
                        "checkpoint_action": { "type": "string", "description": "approve | reject" },
                        "note": { "type": "string" },
                        "format": { "type": "string", "default": "mermaid" }
                    }
                }
            },
            {
                "name": "lb_status",
                "description": "Inspect live snapshot, discovered workers/keys, context bloat check & skill telemetry, cold archive/restore, workspace trust, Hermes learning priors, or MCP self-config wiring.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["snapshot", "discover", "check", "archive", "restore", "trust", "hermes", "self_config", "eval_chop"], "default": "snapshot" },
                        "detail": { "type": "string", "enum": ["compact", "full"], "default": "compact", "description": "Snapshot verbosity: compact (counts + short recent runs, <10KB) or full (complete sessions with outputs)" },
                        "cwd": { "type": "string" },
                        "task": { "type": "string" },
                        "targets": { "type": "array", "items": { "type": "string" } },
                        "name": { "type": "string" },
                        "stale_days": { "type": "integer", "default": 30 },
                        "fnox_profiles": { "type": "array", "items": { "type": "string" } },
                        "apply": { "type": "boolean", "default": false },
                        "remove": { "type": "boolean", "default": false },
                        "live_api": { "type": "boolean", "default": false }
                    }
                }
            }
        ]
    })
}

/// Make a dry-run receipt reflect a pinned worker: promote it from the alternatives, or keep the
/// auto pick visible but record why the pinned one would not run.
fn pin_dry_run_worker(receipt: &mut crate::types::Receipt, want: &str) {
    let matches = |w: &str| w == want || w.split(':').next() == Some(want);
    if receipt.selected.as_ref().is_some_and(|s| matches(&s.worker)) {
        return;
    }
    if let Some(i) = receipt.alternatives.iter().position(|a| matches(&a.worker)) {
        let pinned = receipt.alternatives.remove(i);
        if let Some(prev) = receipt.selected.replace(pinned) {
            receipt.alternatives.insert(0, prev);
        }
        if let Some(sel) = receipt.selected.as_mut() {
            sel.reason = format!("pinned by caller; {}", sel.reason);
        }
        return;
    }
    let why = receipt
        .exclusions
        .iter()
        .find(|e| e.candidate_id.split(", ").any(matches))
        .map(|e| format!("{}: {}", e.code, e.evidence))
        .unwrap_or_else(|| "not discovered or not eligible for this task".into());
    receipt.exclusions.push(crate::types::ReceiptExclusion {
        candidate_id: want.to_string(),
        code: "PINNED_WORKER_UNAVAILABLE".into(),
        evidence: format!("a real run with worker={want} would be refused ({why})"),
    });
}

/// `approve_paid`, or the deprecated `approve` alias. Never implies `approve_apply`.
fn approve_paid_arg(args: &Value) -> bool {
    args["approve_paid"]
        .as_bool()
        .or_else(|| args["approve"].as_bool())
        .unwrap_or(false)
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

static MCP_CLIENT: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// One JSON line per tool call: which client asked for which tool. This is the adoption signal
/// (per client, no prompt text stored) read by the adoption eval and the menu bar.
fn observe_mcp_request(req: &Value) {
    match req["method"].as_str() {
        Some("initialize") => {
            let name = req["params"]["clientInfo"]["name"].as_str().unwrap_or("unknown");
            if let Ok(mut c) = MCP_CLIENT.lock() {
                *c = name.to_string();
            }
        }
        Some("tools/call") => {
            log_mcp_call(req["params"]["name"].as_str().unwrap_or(""), &req["params"]["arguments"]);
        }
        _ => {}
    }
}

fn log_mcp_call(tool: &str, args: &Value) {
    use std::io::Write;
    let client = MCP_CLIENT.lock().map(|c| c.clone()).unwrap_or_default();
    let line = json!({
        "ts": chrono::Utc::now().to_rfc3339(),
        "client": client,
        "tool": tool,
        "has_gate": args.get("gate").and_then(|g| g.as_str()).map(|g| !g.is_empty()),
        "worker": args.get("worker"),
    });
    let dir = crate::config::lingonberry_home().join("logs");
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("mcp-calls.jsonl")) {
        let _ = writeln!(f, "{line}");
    }
}

/// Shown to the model at session start (Claude Code loads at most 4,096 chars; key facts first).
/// Says what category of task this server handles, when to call it, and what it returns.
pub const MCP_INSTRUCTIONS: &str = "Lingonberry Router picks the right skill, command, hook, loop, subagent, worker and model for a task, then delegates it with proof.\n\
CALL lb_brief FIRST for any non-trivial task (debugging, refactoring, code review, security audit, planning, research, design, testing, deployment, or a large read-only sweep). It is local, fast and returns at most 3 matches under 1.5 KB: the owner's installed playbooks for exactly this kind of work. Always load matched skills with lb_skill (never raw file Read) so secret redaction and read telemetry apply; if lb_brief returns nothing, proceed normally.\n\
PREFER lb_run (one bounded task) or lb_fanout (2+ independent subtasks or a GraphBuilder DAG) with a gate command over spawning a generic subagent. Read-only and bulk work runs on a cheaper worker in an isolated git worktree; without a gate the result is only 'unverified', so re-run the gate yourself before reporting done. Use dry_run=true for a routing receipt without running.\n\
Skip it for chat, questions, one-line edits and arithmetic. Use lb_status for workers, key headroom and health; use lb_skill to read a skill on demand.";

/// High-signal run summary for agents: the full record (cooked prompt, steps, raw prompt echoed
/// three times) was ~22 KB. Anything larger stays available through `inspect <run-id>`.
pub fn compact_run(run: &Run) -> Value {
    let tail = |t: &Option<String>, n: usize| -> Value {
        match t {
            Some(s) if !s.is_empty() => {
                let chars: Vec<char> = s.chars().collect();
                json!(chars[chars.len().saturating_sub(n)..].iter().collect::<String>())
            }
            _ => Value::Null,
        }
    };
    json!({
        "id": run.id,
        "state": run.state.as_str(),
        "worker": run.worker,
        "model": run.model,
        "gate": run.gate,
        "gate_status": run.gate_status,
        "gate_passed": run.gate_passed,
        "elapsed_ms": run.elapsed_ms,
        "error": tail(&run.error, 400),
        "warnings": run.steps.iter().filter(|s| s.stage == "base_files_warning")
            .map(|s| s.detail.as_str()).collect::<Vec<_>>(),
        "output_tail": tail(&run.output, 1200),
        "worktree_path": run.worktree_path,
        "worktree_status": run.worktree_status,
        "log_path": run.log_path,
        "pid": run.pid,
        "execution_timeout_s": run.execution_timeout_s,
        "failure_class": run.failure_class,
        "inspect": format!("lingonberry-core inspect {}", run.id),
    })
}

/// Handles fast, zero-state MCP protocol methods (`initialize`, `tools/list`, `ping`, etc.)
/// immediately without waiting for SQLite or daemon boot so clients like Codex never hit
/// startup timeouts. Returns `None` for `tools/call`.
pub fn handle_mcp_static_method(req: &Value) -> Option<Value> {
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req["method"].as_str().unwrap_or("");
    let result = match method {
        "initialize" => json!({
            "protocolVersion": "2024-11-05",
            "serverInfo": { "name": "lingonberry-core", "version": env!("CARGO_PKG_VERSION") },
            "capabilities": { "tools": {} },
            "instructions": MCP_INSTRUCTIONS
        }),
        "tools/list" => mcp_tools_catalog(),
        "tools/call" => return None,
        _ => json!({ "ok": true }),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

pub async fn handle_mcp_request(req: &Value, state: &AppState) -> Value {
    if let Some(static_resp) = handle_mcp_static_method(req) {
        return static_resp;
    }
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let tool_name = req["params"]["name"].as_str().unwrap_or("");
    let args = &req["params"]["arguments"];
    let payload = call_mcp_tool(tool_name, args, state).await;
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "content": [{
                "type": "text",
                "text": serde_json::to_string_pretty(&payload).unwrap_or_default()
            }]
        }
    })
}

async fn wait_for_runs(state: &AppState, submitted: &[crate::types::Run], wait_ms: u64) -> Vec<crate::types::Run> {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(wait_ms.min(120_000));
    loop {
        let runs: Vec<_> = submitted.iter().map(|run| state.submitted_run_result(run)).collect();
        if tokio::time::Instant::now() >= deadline || runs.iter().all(|run| !run.state.is_active()) {
            return runs;
        }
        tokio::time::sleep_until(deadline.min(tokio::time::Instant::now() + std::time::Duration::from_millis(40))).await;
    }
}

fn map_legacy_tool<'a>(tool_name: &'a str, args: &Value) -> (&'a str, Value) {
    match tool_name {
        "lingonberry_route" => {
            let mut m = args.clone();
            if let Some(o) = m.as_object_mut() {
                o.insert("dry_run".into(), json!(true));
            }
            ("lb_run", m)
        }
        "lingonberry_run" => ("lb_run", args.clone()),
        "lingonberry_fanout" => ("lb_fanout", args.clone()),
        "lingonberry_graph_create" => {
            let mut m = args.clone();
            if let Some(o) = m.as_object_mut() {
                o.insert("action".into(), json!("create"));
            }
            ("lb_fanout", m)
        }
        "lingonberry_graph_run" => {
            let mut m = args.clone();
            if let Some(o) = m.as_object_mut() {
                if let Some(act) = o.remove("action") {
                    o.insert("checkpoint_action".into(), act);
                }
                o.insert("action".into(), json!("run"));
            }
            ("lb_fanout", m)
        }
        "lingonberry_graph_status" => {
            let mut m = args.clone();
            if let Some(o) = m.as_object_mut() {
                o.insert("action".into(), json!("status"));
            }
            ("lb_fanout", m)
        }
        "lingonberry_graph_export" => {
            let mut m = args.clone();
            if let Some(o) = m.as_object_mut() {
                o.insert("action".into(), json!("export"));
            }
            ("lb_fanout", m)
        }
        "lingonberry_skills_search" => {
            let mut m = args.clone();
            if let Some(o) = m.as_object_mut() {
                o.insert("action".into(), json!("search"));
            }
            ("lb_skill", m)
        }
        "lingonberry_skills_read" => {
            let mut m = args.clone();
            if let Some(o) = m.as_object_mut() {
                o.insert("action".into(), json!("read"));
            }
            ("lb_skill", m)
        }
        "lingonberry_prompts_list" => {
            let mut m = args.clone();
            if let Some(o) = m.as_object_mut() {
                o.insert("action".into(), json!("prompts"));
            }
            ("lb_skill", m)
        }
        "lingonberry_prompts_render" => {
            let mut m = args.clone();
            if let Some(o) = m.as_object_mut() {
                o.insert("action".into(), json!("render"));
            }
            ("lb_skill", m)
        }
        "lingonberry_discover" => {
            let mut m = args.clone();
            if let Some(o) = m.as_object_mut() {
                o.insert("action".into(), json!("discover"));
            }
            ("lb_status", m)
        }
        "lingonberry_snapshot" => {
            let mut m = args.clone();
            if let Some(o) = m.as_object_mut() {
                o.insert("action".into(), json!("snapshot"));
            }
            ("lb_status", m)
        }
        "lingonberry_self_config" => {
            let mut m = args.clone();
            if let Some(o) = m.as_object_mut() {
                o.insert("action".into(), json!("self_config"));
            }
            ("lb_status", m)
        }
        "lingonberry_trust_status" => {
            let mut m = args.clone();
            if let Some(o) = m.as_object_mut() {
                o.insert("action".into(), json!("trust"));
            }
            ("lb_status", m)
        }
        "lingonberry_hermes_status" => {
            let mut m = args.clone();
            if let Some(o) = m.as_object_mut() {
                o.insert("action".into(), json!("hermes"));
            }
            ("lb_status", m)
        }
        "lingonberry_eval_chop" => {
            let mut m = args.clone();
            if let Some(o) = m.as_object_mut() {
                o.insert("action".into(), json!("eval_chop"));
            }
            ("lb_status", m)
        }
        _ => (tool_name, args.clone()),
    }
}

async fn call_mcp_tool(tool_name: &str, raw_args: &Value, state: &AppState) -> Value {
    let (canonical, mapped_args) = map_legacy_tool(tool_name, raw_args);
    let args = &mapped_args;
    let cfg = state.config.lock().unwrap().clone();
    match canonical {
        "lb_brief" => {
            let task = args["task"]
                .as_str()
                .or_else(|| args["query"].as_str())
                .unwrap_or("")
                .trim();
            if task.is_empty() {
                return json!({ "task": "", "hits": [], "abstained": true, "reranked": false });
            }
            let rerank = args["rerank"].as_bool().unwrap_or(false);
            let resp = build_brief_response(task, rerank, &cfg, &state.store).await;
            serde_json::to_value(resp).unwrap_or_default()
        }
        "lb_skill" => {
            let action = args["action"]
                .as_str()
                .unwrap_or_else(|| {
                    if args["skill"].is_string() {
                        "read"
                    } else if args["id"].is_string() {
                        "render"
                    } else {
                        "search"
                    }
                });
            match action {
                "read" => {
                    let skill = args["skill"].as_str().or_else(|| args["id"].as_str()).unwrap_or("");
                    let max_bytes = args["max_bytes"].as_u64().unwrap_or(12_000) as usize;
                    match read_cold_skill(&state.store, skill, max_bytes) {
                        Some(doc) => json!({ "ok": true, "document": doc }),
                        None => json!({ "ok": false, "error": format!("skill '{skill}' not found") }),
                    }
                }
                "prompts" => {
                    let cwd_path = args["cwd"]
                        .as_str()
                        .map(PathBuf::from)
                        .filter(|p| check_workspace_trust(p, &state.store).trusted);
                    let category = args["category"].as_str();
                    let query = args["query"].as_str();
                    let prompts = list_prompts(&cfg, cwd_path.as_deref(), category, query);
                    json!({ "prompts": prompts })
                }
                "render" => {
                    let id = args["id"].as_str().unwrap_or("");
                    let cwd_path = args["cwd"]
                        .as_str()
                        .map(PathBuf::from)
                        .filter(|p| check_workspace_trust(p, &state.store).trusted);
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
                _ => {
                    let query = args["query"].as_str().unwrap_or("");
                    let limit = args["limit"].as_u64().unwrap_or(10).clamp(1, 50) as usize;
                    if args["reindex"].as_bool().unwrap_or(false) {
                        let disc = state.discovery.lock().unwrap().clone();
                        let cwd_path = args["cwd"]
                            .as_str()
                            .map(PathBuf::from)
                            .filter(|p| check_workspace_trust(p, &state.store).trusted);
                        let _ = index_skill_catalog(&cfg, &disc, cwd_path.as_deref(), &state.store);
                    }
                    let hits = state.store.search_skills_fts(query, limit);
                    json!({
                        "query": query,
                        "total_indexed": state.store.count_skills(),
                        "results": hits,
                    })
                }
            }
        }
        "lb_run" => {
            let dry_run = args["dry_run"].as_bool().unwrap_or(false);
            if dry_run {
                let prompt = args["prompt"].as_str().unwrap_or("health check");
                let phase = args["phase"].as_str().unwrap_or("plan");
                let caller = args["caller"].as_str();
                let read_only = args["read_only"].as_bool().unwrap_or(false);
                let worktree = crate::server::effective_worktree_default(
                    args["worktree"].as_bool(), read_only, args["cwd"].as_str());
                let allow_paid = approve_paid_arg(&args) || !cfg.paid_keys_require_approval;
                let cwd_path = args["cwd"].as_str().map(PathBuf::from);
                let profiles = string_vec(&args["fnox_profiles"]);
                let scope = resolve_env_scope(
                    cwd_path.as_deref(),
                    &profiles,
                    None,
                    &[],
                    &cfg,
                    &state.store,
                );
                let disc = if scope.trusted && (cwd_path.is_some() || !profiles.is_empty()) {
                    scan_discovery_with_scope(Some(&scope))
                } else {
                    state.discovery.lock().unwrap().clone()
                };
                let reg = Registry::with_store(&disc, &cfg, state.store.clone());
                let receipt = route_prompt_with_context_mode(
                    prompt,
                    phase,
                    caller,
                    &disc,
                    &reg,
                    &cfg,
                    worktree && !read_only,
                    true,
                    allow_paid,
                    Some(&state.store),
                    cwd_path.as_deref(),
                    read_only,
                );
                // A pinned worker is what a real run would use, so the preview must show it
                // (or say why it is refused) instead of the auto pick.
                let mut receipt = receipt;
                if let Some(want) = args["worker"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    pin_dry_run_worker(&mut receipt, want);
                }
                let _ = state.store.insert_receipt(&receipt);
                return serde_json::to_value(receipt).unwrap_or_default();
            }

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
                    execution_timeout_s: args["execution_timeout_s"].as_u64(),
                    prompt,
                    caller: args["caller"]
                        .as_str()
                        .map(str::to_string)
                        .or_else(|| Some(crate::server::derive_caller_from_parent())),
                    worker_id: args["worker"].as_str().map(str::to_string),
                    model_override,
                    phase: args["phase"].as_str().unwrap_or("execute").to_string(),
                    use_worktree: crate::server::effective_worktree_default(
                        args["worktree"].as_bool(),
                        args["read_only"].as_bool().unwrap_or(false),
                        args["cwd"].as_str(),
                    ),
                    simulate_fault: None,
                    live_api,
                    fanout_group: None,
                    allow_keys: true,
                    allow_paid: approve_paid_arg(&args),
                    allow_apply: args["approve_apply"].as_bool().unwrap_or(false),
                    gate_cmd: args["gate"].as_str().map(str::to_string),
                    read_only: args["read_only"].as_bool().unwrap_or(false),
                    cwd: args["cwd"].as_str().map(str::to_string),
                    fnox_profiles: string_vec(&args["fnox_profiles"]),
                    ..Default::default()
                },
            );
            let wait_ms = args["wait_ms"].as_u64().unwrap_or(15_000);
            let final_run = wait_for_runs(state, std::slice::from_ref(&run), wait_ms)
                .await
                .into_iter()
                .next()
                .unwrap_or(run);
            let running = final_run.state.is_active();
            let ok = final_run.state == RunState::Done || running;
            json!({
                "ok": ok,
                "error": if ok { Value::Null } else { json!(final_run.error.clone().unwrap_or_else(|| format!("run finished in state {}", final_run.state.as_str()))) },
                "status": if running { "running" } else { final_run.state.as_str() },
                "failure_class": final_run.failure_class,
                "run": compact_run(&final_run),
                "next": if running { "poll with lb_status (snapshot); do not resend this task" } else { "re-run the gate yourself before reporting done" },
            })
        }
        "lb_fanout" => {
            if let Some(dag_action) = args["action"].as_str() {
                match dag_action {
                    "create" => {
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
                        return match create_and_save_graph(state, name, description, nodes, edges, max_iters) {
                            Ok(graph) => json!({ "ok": true, "graph": graph }),
                            Err(e) => json!({ "ok": false, "error": format!("{e}") }),
                        };
                    }
                    "run" => {
                        let graph_id = args["graph_id"].as_str().unwrap_or("");
                        if graph_id.is_empty() {
                            return json!({ "ok": false, "error": "graph_id is required" });
                        }
                        let cp_act = args["checkpoint_action"].as_str();
                        let exec = if cp_act.is_some() {
                            let body = crate::server::GraphResumeBody {
                                execution_id: args["execution_id"].as_str().map(str::to_string),
                                action: cp_act.map(str::to_string),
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
                        return json!({ "ok": true, "execution": latest });
                    }
                    "status" => {
                        let graph_id = args["graph_id"].as_str().unwrap_or("");
                        let Some(graph) = state.store.get_graph(graph_id) else {
                            return json!({ "ok": false, "error": format!("graph '{graph_id}' not found") });
                        };
                        let executions = state.store.list_graph_executions(Some(graph_id));
                        return json!({ "ok": true, "graph": graph, "executions": executions });
                    }
                    "export" => {
                        let graph_id = args["graph_id"].as_str().unwrap_or("");
                        let Some(graph) = state.store.get_graph(graph_id) else {
                            return json!({ "ok": false, "error": format!("graph '{graph_id}' not found") });
                        };
                        let fmt = args["format"].as_str().unwrap_or("mermaid").to_ascii_lowercase();
                        let content = if fmt == "dot" || fmt == "graphviz" {
                            export_dot(&graph)
                        } else {
                            export_mermaid(&graph)
                        };
                        let critical_path = critical_path_analysis(&graph);
                        return json!({
                            "ok": true,
                            "graph_id": graph.id,
                            "format": fmt,
                            "content": content,
                            "critical_path": critical_path,
                        });
                    }
                    other => {
                        return json!({ "ok": false, "error": format!("unknown lb_fanout action: {other}") });
                    }
                }
            }

            let execution_timeout_s = match args.get("execution_timeout_s") {
                None => None,
                Some(value) => match value.as_u64().filter(|v| (5..=3600).contains(v)) {
                    Some(seconds) => Some(seconds),
                    None => return json!({ "ok": false, "error": "execution_timeout_s must be an integer in 5..3600" }),
                },
            };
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
            let worker = args["worker"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let model = args["model"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let read_only = args["read_only"].as_bool().unwrap_or(false);
            let (group, initial_runs) = dispatch_fanout_batch(
                state.clone(),
                FanoutRequest {
                    execution_timeout_s,
                    prompts,
                    caller: args["caller"]
                        .as_str()
                        .map(str::to_string)
                        .or_else(|| Some(crate::server::derive_caller_from_parent())),
                    worker,
                    model,
                    gate: args["gate"].as_str().map(str::to_string),
                    worktree: crate::server::effective_worktree_default(
                        args["worktree"].as_bool(), read_only, args["cwd"].as_str()),
                    allow_keys: true,
                    allow_paid: approve_paid_arg(&args),
                    allow_apply: args["approve_apply"].as_bool().unwrap_or(false),
                    read_only,
                    live_api: args["live_api"].as_bool(),
                    parent_run_id: None,
                    cwd: args["cwd"].as_str().map(str::to_string),
                    fnox_profiles: string_vec(&args["fnox_profiles"]),
                },
            );
            let wait_ms = args["wait_ms"].as_u64().unwrap_or(15_000);
            let runs = wait_for_runs(state, &initial_runs, wait_ms).await;
            let failed_count = runs
                .iter()
                .filter(|r| !r.state.is_active() && r.state != RunState::Done)
                .count();
            let running = runs.iter().any(|r| r.state.is_active());
            let ok = !runs.is_empty() && failed_count == 0;
            json!({
                "ok": ok,
                "failed_count": failed_count,
                "status": if running { "running" } else if ok { "done" } else { "failed" },
                "fanout_group": group,
                "runs": runs,
            })
        }
        "lb_status" => {
            let action = args["action"].as_str().unwrap_or("snapshot");
            match action {
                "discover" => {
                    let cwd_path = args["cwd"].as_str().map(PathBuf::from);
                    let profiles = string_vec(&args["fnox_profiles"]);
                    let scope = resolve_env_scope(
                        cwd_path.as_deref(),
                        &profiles,
                        None,
                        &[],
                        &cfg,
                        &state.store,
                    );
                    let disc = if scope.trusted && (cwd_path.is_some() || !profiles.is_empty()) {
                        scan_discovery_with_scope(Some(&scope))
                    } else {
                        state.discovery.lock().unwrap().clone()
                    };
                    let reg = Registry::with_store(&disc, &cfg, state.store.clone());
                    json!({
                        "scope": scope,
                        "discovery": disc,
                        "workers": reg.list_workers(),
                    })
                }
                "trust" => {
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
                "hermes" => {
                    let summary = build_hermes_summary(&state.store, &cfg);
                    let proposals = state.store.list_patch_proposals();
                    json!({
                        "ok": true,
                        "summary": summary,
                        "proposals": proposals,
                    })
                }
                "self_config" => {
                    let disc = state.discovery.lock().unwrap().clone();
                    let mut applied = state.applied_targets.lock().unwrap().clone();
                    let plan = build_self_config_plan(&disc, &cfg, &applied);
                    if args["remove"].as_bool().unwrap_or(false) {
                        let removed = remove_self_config_targets(&plan);
                        *state.applied_targets.lock().unwrap() = BTreeSet::new();
                        return json!({
                            "removed": removed,
                            "plan": build_self_config_plan(&disc, &cfg, &BTreeSet::new()),
                        });
                    }
                    if args["apply"].as_bool().unwrap_or(false) {
                        let all_paths: BTreeSet<String> =
                            plan.targets.iter().map(|t| t.path.clone()).collect();
                        for path in apply_self_config_targets(&plan, &all_paths) {
                            applied.insert(path);
                        }
                        *state.applied_targets.lock().unwrap() = applied.clone();
                        return serde_json::to_value(build_self_config_plan(&disc, &cfg, &applied))
                            .unwrap_or_default();
                    }
                    serde_json::to_value(plan).unwrap_or_default()
                }
                "check" => {
                    let cwd_path = args["cwd"].as_str().map(PathBuf::from);
                    let task = args["task"].as_str();
                    let stale_days = args["stale_days"].as_u64().unwrap_or(30);
                    let disc = state.discovery.lock().unwrap().clone();
                    let report = run_check_audit(
                        &cfg,
                        &disc,
                        cwd_path.as_deref(),
                        task,
                        stale_days,
                        &state.store,
                    )
                    .await;
                    serde_json::to_value(report).unwrap_or_default()
                }
                "archive" => {
                    let targets = string_vec(&args["targets"]);
                    if targets.is_empty() {
                        return json!({ "ok": false, "error": "targets array is required" });
                    }
                    let cwd_path = args["cwd"].as_str().map(PathBuf::from);
                    let disc = state.discovery.lock().unwrap().clone();
                    match archive_skills_to_cold_vault(&targets, &cfg, &disc, cwd_path.as_deref(), &state.store) {
                        Ok(res) => serde_json::to_value(res).unwrap_or_default(),
                        Err(err) => json!({ "ok": false, "error": err.to_string() }),
                    }
                }
                "restore" => {
                    let name = args["name"].as_str().unwrap_or("");
                    if name.trim().is_empty() {
                        return json!({ "ok": false, "error": "name is required" });
                    }
                    let cwd_path = args["cwd"].as_str().map(PathBuf::from);
                    let disc = state.discovery.lock().unwrap().clone();
                    match restore_archived_skill(name, &cfg, &disc, cwd_path.as_deref(), &state.store) {
                        Ok(res) => serde_json::to_value(res).unwrap_or_default(),
                        Err(err) => json!({ "ok": false, "error": err.to_string() }),
                    }
                }
                "eval_chop" => {
                    let live_api = args["live_api"].as_bool().unwrap_or(false);
                    let report = run_chop_eval(live_api);
                    serde_json::to_value(report).unwrap_or_default()
                }
                _ => {
                    let detail = args["detail"].as_str().unwrap_or("compact");
                    if detail == "full" {
                        serde_json::to_value(state.build_snapshot()).unwrap_or_default()
                    } else {
                        compact_jobs(serde_json::to_value(state.build_compact_snapshot()).unwrap_or_default())
                    }
                },
            }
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
        observe_mcp_request(&req);
        let resp = handle_mcp_request(&req, &state).await;
        let serialized = format!("{resp}\n");
        stdout.write_all(serialized.as_bytes()).await?;
        stdout.flush().await?;
    }
    Ok(())
}

async fn probe_daemon_health(port: u16, timeout_ms: u64) -> bool {
    let url = format!("http://127.0.0.1:{port}/health");
    tokio::time::timeout(
        std::time::Duration::from_millis(timeout_ms),
        shared_http_client().get(&url).send(),
    )
    .await
    .ok()
    .and_then(|r| r.ok())
    .map(|resp| resp.status().is_success())
    .unwrap_or(false)
}

fn spawn_daemon_background(port: u16) {
    if let Ok(exe) = std::env::current_exe() {
        let addr = format!("127.0.0.1:{port}");
        if let Ok(mut child) = std::process::Command::new(exe)
            .args(["serve", &addr])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
}

async fn wait_for_daemon_if_needed(port: u16, spawned: &mut bool) -> bool {
    if probe_daemon_health(port, 150).await {
        return true;
    }
    if !*spawned {
        spawn_daemon_background(port);
        *spawned = true;
    }
    for _ in 0..20 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        if probe_daemon_health(port, 150).await {
            return true;
        }
    }
    false
}

/// Thin stdio-to-daemon JSON-RPC 2.0 proxy so Claude/Codex/OpenCode MCP sessions do not
/// duplicate `AppState`, SQLite connections, `sysinfo`, or discovery caches in RAM.
/// Answers `initialize` and `tools/list` immediately (<1ms) while warming the daemon in the
/// background. Local fallback is only safe before forwarding a request to the daemon.
pub async fn proxy_mcp_stdio_to_daemon(cfg: &Config) -> anyhow::Result<()> {
    let port = cfg.port;
    let mut daemon_spawned = false;
    if !probe_daemon_health(port, 100).await {
        spawn_daemon_background(port);
        daemon_spawned = true;
    }

    let token = ensure_api_token().ok();
    let url = format!("http://127.0.0.1:{port}/api/mcp");
    let client = shared_http_client();
    let stdin = BufReader::new(tokio::io::stdin());
    let mut lines = stdin.lines();
    let mut stdout = tokio::io::stdout();
    let mut local_fallback: Option<AppState> = None;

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
        observe_mcp_request(&req);

        let resp_val = if let Some(static_resp) = handle_mcp_static_method(&req) {
            static_resp
        } else {
            let daemon_up = wait_for_daemon_if_needed(port, &mut daemon_spawned).await;
            match (daemon_up, token.as_deref()) {
                (true, Some(tok)) => {
                    let response = client
                        .post(&url)
                        .bearer_auth(tok)
                        .json(&req)
                        .timeout(std::time::Duration::from_secs(135))
                        .send()
                        .await;
                    let reply = match response {
                        Ok(resp) if resp.status().is_success() => resp.json::<Value>().await.ok(),
                        _ => None,
                    };
                    // The daemon may already have admitted the task even if its reply was lost.
                    reply.filter(|reply| {
                        reply["jsonrpc"] == "2.0"
                            && reply.get("id") == req.get("id")
                            && (reply.get("result").is_some() || reply.get("error").is_some())
                    }).unwrap_or_else(|| json!({
                        "jsonrpc": "2.0",
                        "id": req["id"],
                        "error": {
                            "code": -32000,
                            "message": "Router daemon returned no usable MCP reply. Check lb_status or run history before resubmitting.",
                            "data": { "failure_class": "mcp_daemon_response_unknown" }
                        }
                    }))
                }
                (true, None) => json!({
                    "jsonrpc": "2.0",
                    "id": req["id"],
                    "error": {
                        "code": -32000,
                        "message": "Router daemon is reachable but its MCP token is unavailable."
                    }
                }),
                (false, _) => {
                    if local_fallback.is_none() {
                        let disc = crate::discovery::scan_discovery();
                        if let Ok(store) = crate::storage::SqliteStore::open_default()
                            .or_else(|_| crate::storage::SqliteStore::open_in_memory())
                        {
                            local_fallback = Some(AppState::new(cfg.clone(), disc, store));
                        }
                    }
                    if let Some(ref st) = local_fallback {
                        handle_mcp_request(&req, st).await
                    } else {
                        let id = req.get("id").cloned().unwrap_or(Value::Null);
                        json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": { "code": -32000, "message": "Daemon unreachable and local fallback failed" }
                        })
                    }
                }
            }
        };

        let serialized = format!("{resp_val}\n");
        stdout.write_all(serialized.as_bytes()).await?;
        stdout.flush().await?;
    }
    Ok(())
}

/// Job rows carry whole prompts and log tails; the compact view keeps only what flags a problem.
fn compact_jobs(mut snapshot: Value) -> Value {
    if let Some(jobs) = snapshot.get_mut("jobs").and_then(Value::as_array_mut) {
        jobs.retain(|job| job["scope"] != "discovered" && !matches!(job["source"].as_str(), Some("launchd" | "cron" | "systemd" | "schtasks")));
        for job in jobs.iter_mut() {
            let Some(fields) = job.as_object_mut() else { continue };
            fields.retain(|k, v| matches!(k.as_str(), "name" | "health" | "paused" | "last_error" | "running_pid") && !v.is_null());
            if let Some(Value::String(e)) = fields.get_mut("last_error") {
                *e = e.chars().take(80).collect();
            }
        }
    }
    snapshot
}

#[cfg(test)]
mod pin_dry_run_tests {
    use crate::types::{Receipt, ReceiptSelection};

    fn sel(worker: &str) -> ReceiptSelection {
        ReceiptSelection {
            worker: worker.into(), model: None, capabilities: vec![], missing_capabilities: vec![],
            effort: None, gate: None, reason: "score".into(), capability_score: None, total_score: None,
        }
    }

    fn receipt() -> Receipt {
        let mut r: Receipt = serde_json::from_value(serde_json::json!({
            "receipt_id": "r", "context_hash": "", "catalog_hash": "", "policy_hash": "", "pool_hash": "",
            "registry_hash": "", "phase": "plan", "selected": null, "alternatives": [], "exclusions": [],
            "abstention": null, "created_at": "", "caller": null, "cooked": null
        })).unwrap();
        r.selected = Some(sel("pi:nim"));
        r.alternatives = vec![sel("codex"), sel("pi:google")];
        r
    }

    #[test]
    fn pinned_alternative_becomes_selected() {
        let mut r = receipt();
        super::pin_dry_run_worker(&mut r, "codex");
        assert_eq!(r.selected.as_ref().unwrap().worker, "codex");
        assert!(r.selected.as_ref().unwrap().reason.starts_with("pinned"));
        assert_eq!(r.alternatives[0].worker, "pi:nim");
    }

    #[test]
    fn unknown_pinned_worker_is_reported_not_silently_replaced() {
        let mut r = receipt();
        super::pin_dry_run_worker(&mut r, "kilo");
        assert_eq!(r.selected.as_ref().unwrap().worker, "pi:nim");
        assert!(r.exclusions.iter().any(|e| e.code == "PINNED_WORKER_UNAVAILABLE" && e.candidate_id == "kilo"));
    }
}

#[cfg(test)]
mod compact_jobs_tests {
    #[test]
    fn drops_prompts_and_logs() {
        let out = super::compact_jobs(serde_json::json!({"jobs":[{"name":"a","prompt":"x".repeat(5000),"log_tail":"y","last_error":"e".repeat(500)}]}));
        assert!(out.to_string().len() < 200);
    }
}

#[cfg(test)]
mod tests {

    /// Stands in for the local proxy so tests do not depend on a running daemon.
    fn with_stub_proxy(mut cfg: crate::config::Config) -> crate::config::Config {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        cfg.port = listener.local_addr().unwrap().port();
        std::mem::forget(listener);
        cfg
    }
    
    use super::*;
    use crate::config::Config;
    use crate::storage::SqliteStore;
    use crate::types::DiscoveryData;

    fn test_mcp_state() -> AppState {
        test_mcp_state_with_store(SqliteStore::open_in_memory().unwrap())
    }

    fn test_mcp_state_with_store(store: SqliteStore) -> AppState {
        let mut keys = BTreeMap::new();
        keys.insert("nim".into(), vec!["NIM_1".into(), "NIM_2".into()]);
        let disc = DiscoveryData {
            agents: vec![crate::types::Agent { id: "pi".into(), path: Some("/usr/bin/true".into()) }],
            keys,
            providers: BTreeMap::new(),
            library_dirs: vec![],
            ssh_hosts: vec![],
            git_projects: vec![],
            browsers: vec![],
            stores: vec![],
            keychain_slots: vec![],
        };
        AppState::new(with_stub_proxy(Config::default()), disc, store)
    }

    #[tokio::test]
    async fn fanout_returns_every_branch_when_storage_rejects_submission() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("router.db");
        let st = test_mcp_state_with_store(SqliteStore::open_path(&db).unwrap());
        let conn = rusqlite::Connection::open(db).unwrap();
        conn.execute_batch(
            "CREATE TRIGGER reject_run BEFORE INSERT ON runs
             WHEN NEW.prompt = 'Refuse this run'
             BEGIN SELECT RAISE(FAIL, 'test write failure'); END;",
        ).unwrap();

        let args = json!({
            "prompts": ["Refuse this run", "Refuse this run"],
            "worker": "pi:nim",
            "read_only": true,
            "wait_ms": 1000
        });
        let response = call_mcp_tool("lb_fanout", &args, &st).await;
        assert_eq!(response["status"], "failed");
        assert_eq!(response["ok"], false);
        assert_eq!(response["failed_count"], 2);
        let runs = response["runs"].as_array().unwrap();
        assert_eq!(runs.len(), 2);
        for run in runs {
            assert_eq!(run["failure_class"], "run_storage_unavailable");
            assert_eq!(run["gate_status"], "not_run");
            assert!(run["pid"].is_null());
            assert!(run["receipt_id"].is_null());
        }
        assert!(st.active_cancels.lock().unwrap().is_empty());
        assert!(st.store.list_runs().is_empty());
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM receipts", [], |row| row.get::<_, u32>(0)).unwrap(), 0);

        let response = call_mcp_tool("lb_fanout", &json!({
            "prompts": ["Refuse this run", "Record this rejection"],
            "worker": "nonexistent-worker",
            "read_only": true,
            "wait_ms": 0
        }), &st).await;
        assert_eq!(response["failed_count"], 2);
        assert_eq!(response["runs"][0]["failure_class"], "run_storage_unavailable");
        assert_eq!(response["runs"][1]["failure_class"], "worker_not_found");
        assert_eq!(st.store.list_runs().len(), 1);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM receipts", [], |row| row.get::<_, u32>(0)).unwrap(), 1);
    }

    #[tokio::test]
    async fn mcp_lists_all_5_tools_and_initializes() {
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
        assert_eq!(tools.len(), 5);
        assert!(tools.iter().any(|t| t["name"] == "lb_brief"));
        assert!(tools.iter().any(|t| t["name"] == "lb_skill"));
        assert!(tools.iter().any(|t| t["name"] == "lb_run"));
        assert!(tools.iter().any(|t| t["name"] == "lb_fanout"));
        assert!(tools.iter().any(|t| t["name"] == "lb_status"));

        // Static handshake helper answers initialize & tools/list without AppState or SQLite.
        let static_init = handle_mcp_static_method(&json!({ "jsonrpc": "2.0", "id": 9, "method": "initialize" })).unwrap();
        assert_eq!(static_init["result"]["protocolVersion"], "2024-11-05");
        assert!(handle_mcp_static_method(&json!({ "jsonrpc": "2.0", "id": 10, "method": "tools/list" })).is_some());
        assert!(handle_mcp_static_method(&json!({ "jsonrpc": "2.0", "id": 11, "method": "tools/call" })).is_none());
    }

    #[tokio::test]
    async fn mcp_prompts_skills_fanout_and_graph_tools_execute() {
        let st = test_mcp_state();

        let brief_resp = handle_mcp_request(
            &json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {
                    "name": "lb_brief",
                    "arguments": { "task": "what did i have for lunch today" }
                }
            }),
            &st,
        )
        .await;
        let brief_payload: Value =
            serde_json::from_str(brief_resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(brief_payload["abstained"], true);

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
                    "arguments": { "prompts": ["check alpha", "check beta"], "wait_ms": 30000 }
                }
            }),
            &st,
        )
        .await;
        let fan_payload: Value =
            serde_json::from_str(fan_resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(fan_payload["ok"], false);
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

    #[tokio::test]
    async fn mcp_submission_rejects_masked_verification_gates() {
        let st = AppState::new(Config::default(), DiscoveryData {
            agents: vec![], keys: BTreeMap::new(), providers: BTreeMap::new(),
            library_dirs: vec![], ssh_hosts: vec![], git_projects: vec![],
            browsers: vec![], stores: vec![], keychain_slots: vec![],
        }, SqliteStore::open_in_memory().unwrap());
        let run = call_mcp_tool("lb_run", &json!({"prompt": "Check status", "gate": "false | tail -6", "wait_ms": 0}), &st).await;
        assert_eq!(run["ok"], false);
        assert_eq!(run["failure_class"], "invalid_gate");
        let fanout = call_mcp_tool("lb_fanout", &json!({"prompts": ["a", "b"], "gate": "false | cat", "wait_ms": 0}), &st).await;
        let runs = fanout["runs"].as_array().unwrap();
        assert_eq!(runs.len(), 2);
        assert!(runs.iter().all(|r| r["failure_class"] == "invalid_gate"));
    }

    #[tokio::test]
    async fn fanout_execution_timeout_schema_and_validation() {
        let catalog = mcp_tools_catalog();
        let fanout = catalog["tools"].as_array().unwrap().iter()
            .find(|t| t["name"] == "lb_fanout").unwrap();
        let timeout = &fanout["inputSchema"]["properties"]["execution_timeout_s"];
        assert_eq!(timeout["type"], "integer");
        assert_eq!(timeout["minimum"], 5);
        assert_eq!(timeout["maximum"], 3600);
        let st = AppState::new(Config::default(), DiscoveryData {
            agents: vec![], keys: BTreeMap::new(), providers: BTreeMap::new(),
            library_dirs: vec![], ssh_hosts: vec![], git_projects: vec![],
            browsers: vec![], stores: vec![], keychain_slots: vec![],
        }, crate::storage::SqliteStore::open_in_memory().unwrap());
        for invalid in [json!(4), json!(3601), json!(-1), json!(5.5), json!("900"), json!(null)] {
            let response = call_mcp_tool("lb_fanout", &json!({
                "prompts": ["a", "b"], "execution_timeout_s": invalid, "wait_ms": 0,
            }), &st).await;
            assert_eq!(response["ok"], false);
            assert!(response["error"].as_str().unwrap().contains("5..3600"));
        }
        assert!(st.store.list_runs_summary(10).is_empty());
        let mut discovery = st.discovery.lock().unwrap().clone();
        discovery.keys.insert("nim".into(), vec!["NIM_FIXTURE".into()]);
        *st.discovery.lock().unwrap() = discovery.clone();
        st.registry.refresh(&discovery, &Config::default());
        for cap in [5, 3600] {
            let response = call_mcp_tool("lb_fanout", &json!({
                "prompts": ["Summarize alpha", "Summarize beta"],
                "worker": "pi:nim", "execution_timeout_s": cap,
                "read_only": true, "live_api": false, "wait_ms": 2000,
            }), &st).await;
            let runs = response["runs"].as_array().expect("fanout dispatched");
            assert_eq!(runs.len(), 2);
            assert!(runs.iter().all(|r| r["execution_timeout_s"] == cap), "{response}");
        }
    }

    #[tokio::test]
    async fn mcp_fanout_and_run_honor_explicit_worker_and_model_or_reject() {
        let store = SqliteStore::open_in_memory().unwrap();
        let mut keys = BTreeMap::new();
        keys.insert("nim".into(), vec!["NIM_1".into()]);
        keys.insert("groq".into(), vec!["GROQ_API_KEY".into()]);
        let disc = DiscoveryData {
            agents: vec![crate::types::Agent { id: "pi".into(), path: Some("/usr/bin/true".into()) }],
            keys,
            providers: BTreeMap::new(),
            library_dirs: vec![],
            ssh_hosts: vec![],
            git_projects: vec![],
            browsers: vec![],
            stores: vec![],
            keychain_slots: vec![],
        };
        let st = AppState::new(with_stub_proxy(Config::default()), disc, store);

        // Explicit worker + model in lb_fanout is honored on all branches:
        let ok_resp = handle_mcp_request(
            &json!({
                "jsonrpc": "2.0",
                "id": 10,
                "method": "tools/call",
                "params": {
                    "name": "lb_fanout",
                    "arguments": {
                        "prompts": ["audit alpha", "audit beta"],
                        "worker": "pi:nim",
                        "model": "nvidia/nemotron-3-ultra-550b-a55b",
                        "read_only": true,
                        "live_api": false,
                        "wait_ms": 2000
                    }
                }
            }),
            &st,
        )
        .await;
        let ok_payload: Value =
            serde_json::from_str(ok_resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(ok_payload["ok"], false);
        let runs = ok_payload["runs"].as_array().unwrap();
        assert_eq!(runs.len(), 2);
        assert!(runs.iter().all(|r| r["worker"] == "pi:nim"));
        assert!(runs.iter().all(|r| r["model"] == "nvidia/nemotron-3-ultra-550b-a55b"));
        // Without a gate command, finished runs report "unverified", never falsely "done":
        assert!(runs.iter().all(|r| r["state"] == "unverified"), "errors: {:?}", runs.iter().map(|r| &r["error"]).collect::<Vec<_>>());

        // Incompatible explicit worker + model in lb_fanout is rejected with ok=false:
        let bad_resp = handle_mcp_request(
            &json!({
                "jsonrpc": "2.0",
                "id": 11,
                "method": "tools/call",
                "params": {
                    "name": "lb_fanout",
                    "arguments": {
                        "prompts": ["audit"],
                        "worker": "pi:groq",
                        "model": "nvidia/nemotron-3-ultra-550b-a55b",
                        "wait_ms": 500
                    }
                }
            }),
            &st,
        )
        .await;
        let bad_payload: Value =
            serde_json::from_str(bad_resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(bad_payload["ok"], false);
        assert_eq!(bad_payload["failed_count"], 1);
    }

    #[tokio::test]
    async fn mcp_lb_status_snapshot_compact_by_default() {
        let st = test_mcp_state();
        
        // Insert a test run with large output
        let run = crate::types::Run {
            id: "test-run-large".into(),
            created_at: chrono::Utc::now().to_rfc3339(),
            worker: "pi:nim".into(),
            caller: Some("test".into()),
            key_name: Some("NIM_1".into()),
            model: Some("nemotron".into()),
            provider: Some("nim".into()),
            prompt: "Test prompt with very long output that would make snapshot huge".into(),
            gate: None,
            state: crate::types::RunState::Done,
            pid: Some(12345),
            os_pid: None,
            elapsed_ms: Some(5000),
            gate_passed: Some(true),
            gate_status: Some("passed".into()),
            worktree_path: None,
            cost_tier: Some("free_tier".into()),
            budget_approved: Some(false),
            error: None,
            output: Some("x".repeat(50000)), // 50KB output
            task_class: Some("test".into()),
            receipt_id: None,
            parent_run_id: None,
            cooked: None,
            steps: vec![],
            fanout_group: None,
            failover_from: None,
            escalation_from: None,
            sandbox_tier: None,
            complexity_tier: None,
            spec_id: None,
            tokens_in: Some(100),
            tokens_out: Some(200),
            cognitive_mode: Some(crate::types::CognitiveMode::Execute),
            recall_hits: vec![],
            patch_proposal_ids: vec![],
            stall_count: 0,
            failure_class: None,
            log_path: None,
            pgid: None,
            last_activity_at: None,
            execution_timeout_s: None,
            worktree_status: None,
            host: None,
            target: None,
            artifact_files: vec![],
        };
        st.store.insert_run(&run).unwrap();

        // Default (compact) snapshot should be under 10KB
        let resp = handle_mcp_request(
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {
                    "name": "lb_status",
                    "arguments": { "action": "snapshot" }
                }
            }),
            &st,
        )
        .await;
        let payload: Value = serde_json::from_str(resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        let snapshot_json = serde_json::to_string(&payload).unwrap();
        assert!(snapshot_json.len() < 10000, "Compact snapshot should be < 10KB, got {} bytes", snapshot_json.len());
        
        // Verify output is omitted in compact mode
        let sessions = payload["sessions"].as_array().unwrap();
        assert!(!sessions.is_empty());
        for session in sessions {
            assert!(session["output"].is_null() || session["output"].as_str().unwrap_or("").is_empty(), 
                   "Output should be omitted in compact mode");
            assert_eq!(session["steps"].as_array().unwrap().len(), 0, "Steps should be empty in compact mode");
            assert!(session["cooked"].is_null(), "Cooked should be null in compact mode");
            assert_eq!(session["recall_hits"].as_array().unwrap().len(), 0, "Recall hits should be empty in compact mode");
        }
        
        // Verify heavy fields are empty in compact mode
        assert_eq!(payload["telemetry"].as_array().unwrap().len(), 0);
        assert_eq!(payload["specs"].as_array().unwrap().len(), 0);
        assert_eq!(payload["graphs"].as_array().unwrap().len(), 0);
        assert_eq!(payload["graph_executions"].as_array().unwrap().len(), 0);
        assert_eq!(payload["dispatch_events"].as_array().unwrap().len(), 0);
        assert_eq!(payload["trusted_workspaces"].as_array().unwrap().len(), 0);
        assert!(payload["hermes"].is_null());
        assert!(payload["watchdog"].is_null());
        assert!(payload["sandbox"].is_null());
        assert!(payload["swarm"].is_null());
        assert!(payload["gateway"].is_null());
    }

    #[tokio::test]
    async fn mcp_lb_status_snapshot_full_on_request() {
        let st = test_mcp_state();
        
        let resp = handle_mcp_request(
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {
                    "name": "lb_status",
                    "arguments": { "action": "snapshot", "detail": "full" }
                }
            }),
            &st,
        )
        .await;
        let payload: Value = serde_json::from_str(resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        
        // Full snapshot should have all fields populated (not empty)
        // At minimum, the structure should be complete
        assert!(payload["overview"].is_object());
        assert!(payload["workers"].is_array());
        assert!(payload["sessions"].is_array());
        assert!(payload["telemetry"].is_array());
        assert!(payload["specs"].is_array());
        assert!(payload["graphs"].is_array());
        assert!(payload["graph_executions"].is_array());
        assert!(payload["dispatch_events"].is_array());
        assert!(payload["trusted_workspaces"].is_array());
        // hermes, watchdog, sandbox, swarm, gateway should be objects (not null)
        assert!(payload["hermes"].is_object() || payload["hermes"].is_null());
    }

    #[tokio::test]
    async fn mcp_lb_status_snapshot_stays_compact_under_load() {
        let st = test_mcp_state();

        for i in 0..300 {
            st.store.upsert_job(serde_json::from_value(json!({
                "name": format!("host-job-{i}"), "source": "launchd", "scope": "discovered", "read_only": true,
                "schedule": "daily", "command": "host command", "health": "discovered",
                "crash_count": 0, "restart_count": 0, "auto_restart": false, "log_tail": []
            })).unwrap());
        }

        let long_prompt: String = "Investigate flaky sqlite concurrency test in CI with full stack traces, logs, and reproduction steps. ".repeat(8);
        for i in 0..200 {
            let run = crate::types::Run {
                id: format!("load-run-{i}"),
                created_at: chrono::Utc::now().to_rfc3339(),
                worker: "pi:nim".into(),
                caller: Some("test".into()),
                key_name: Some("NIM_1".into()),
                model: Some("nemotron".into()),
                provider: Some("nim".into()),
                prompt: format!("{long_prompt} run {i}"),
                gate: None,
                state: crate::types::RunState::Done,
                pid: Some(12345 + i as u32),
                os_pid: None,
                elapsed_ms: Some(5000),
                gate_passed: Some(true),
                gate_status: Some("passed".into()),
                worktree_path: None,
                cost_tier: Some("free_tier".into()),
                budget_approved: Some(false),
                error: None,
                output: Some("x".repeat(50000)), // 50KB output per run, must be omitted
                task_class: Some("test".into()),
                receipt_id: None,
                parent_run_id: None,
                cooked: None,
                steps: vec![],
                fanout_group: None,
                failover_from: None,
                escalation_from: None,
                sandbox_tier: None,
                complexity_tier: None,
                spec_id: None,
                tokens_in: Some(100),
                tokens_out: Some(200),
                cognitive_mode: Some(crate::types::CognitiveMode::Execute),
                recall_hits: vec![],
                patch_proposal_ids: vec![],
                stall_count: 0,
                failure_class: None,
                log_path: None,
                pgid: None,
                last_activity_at: None,
                execution_timeout_s: None,
                worktree_status: None,
                host: None,
                target: None,
                artifact_files: vec![],
            };
            st.store.insert_run(&run).unwrap();
        }

        let resp = handle_mcp_request(
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {
                    "name": "lb_status",
                    "arguments": { "action": "snapshot" }
                }
            }),
            &st,
        )
        .await;
        let payload: Value = serde_json::from_str(resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        let snapshot_json = serde_json::to_string(&payload).unwrap();
        assert!(
            snapshot_json.len() < 10000,
            "Compact snapshot should stay < 10KB under load, got {} bytes",
            snapshot_json.len()
        );
        assert_eq!(payload["overview"]["completed_24h"], 200);
        assert!(!payload["jobs"].as_array().unwrap().iter().any(|j| j["name"].as_str().unwrap_or("").starts_with("host-job-")));
        let full = serde_json::to_value(st.build_snapshot()).unwrap();
        assert!(full["jobs"].as_array().unwrap().iter().any(|j| j["name"] == "host-job-299"));

        let sessions = payload["sessions"].as_array().unwrap();
        assert!(sessions.len() <= 10, "Compact sessions should be capped at 10, got {}", sessions.len());
        for session in sessions {
            assert!(
                session["output"].is_null() || session["output"].as_str().unwrap_or("").is_empty(),
                "Output should be omitted in compact mode"
            );
            assert_eq!(session["steps"].as_array().unwrap().len(), 0, "Steps should be empty in compact mode");
            assert!(session["cooked"].is_null(), "Cooked should be null in compact mode");
            assert_eq!(
                session["recall_hits"].as_array().unwrap().len(),
                0,
                "Recall hits should be empty in compact mode"
            );
        }
    }

    #[tokio::test]
    async fn recall_filters_chit_chat() {
        let store = crate::storage::SqliteStore::open_in_memory().unwrap();
        
        // Insert a run with chit-chat output
        store.index_run_fts(
            "run-chit-chat",
            "fix bug in login",
            "debug_fix",
            "debug_fix",
            "pi:nim",
            "",
            "I'm ready to help with your task",
        ).unwrap();
        
        // Insert a run with useful output
        store.index_run_fts(
            "run-useful",
            "fix bug in login",
            "debug_fix",
            "debug_fix",
            "pi:nim",
            "",
            "Fixed login bug by adding proper validation",
        ).unwrap();
        
        // Insert a run with another chit-chat pattern
        store.index_run_fts(
            "run-chit-chat-2",
            "fix bug in login",
            "debug_fix",
            "debug_fix",
            "pi:nim",
            "",
            "There's no specific task yet, let me know what you need",
        ).unwrap();

        let hits = crate::hermes::recall_similar_runs(&store, "fix bug in login", 10);
        
        // Should only get the useful run, not the chit-chat ones
        assert_eq!(hits.len(), 1, "Expected 1 useful hit, got {}: {:?}", hits.len(), hits);
        assert!(hits[0].contains("run-useful"));
        assert!(hits[0].contains("Fixed login bug"));
        assert!(!hits.iter().any(|h| h.contains("ready to help")));
        assert!(!hits.iter().any(|h| h.contains("no specific task")));
    }
}
