//! Outbound-only Channel Gateway (Telegram long-polling, Slack Socket Mode, Discord Gateway)
//! sharing one composite-session SQLite store, `~/.lingonberry/memory/MEMORY.md`,
//! owner allowlist verification, confirmation tokens for paid/destructive actions, and full
//! remote prompt dispatch + ticket/checkpoint/proposal approvals + PID kill switches.

use crate::config::{lingonberry_home, Config};
use crate::discovery::redact_secrets;
use crate::hermes::apply_patch_proposal;
use crate::keychain::{load_keychain_index, resolve_keychain_secret};
use crate::server::{
    dispatch_fanout_batch, dispatch_run_async, resume_graph_execution, AppState, DispatchOptions,
    FanoutRequest, GraphResumeBody,
};
use crate::storage::SqliteStore;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

static TG_CONNECTED: AtomicBool = AtomicBool::new(false);
static SLACK_CONNECTED: AtomicBool = AtomicBool::new(false);
static DISCORD_CONNECTED: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone)]
struct PendingChannelCommand {
    sender_id: String,
    is_fanout: bool,
    prompt: String,
    allow_paid: bool,
    created_at_s: f64,
}

static PENDING_CONFIRMS: OnceLock<Mutex<HashMap<String, PendingChannelCommand>>> = OnceLock::new();

fn pending_confirm_map() -> &'static Mutex<HashMap<String, PendingChannelCommand>> {
    PENDING_CONFIRMS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn now_sec() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelBridgeStatus {
    pub id: String,
    pub label: String,
    pub transport: String,
    pub enabled: bool,
    pub connected: bool,
    pub session_key_prefix: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GatewayMemorySummary {
    pub memory_path: String,
    pub steering_dir: String,
    pub entries_count: usize,
    pub channels: Vec<ChannelBridgeStatus>,
}

pub fn memory_dir() -> PathBuf {
    lingonberry_home().join("memory")
}

pub fn ensure_gateway_memory() -> PathBuf {
    let dir = memory_dir();
    let _ = fs::create_dir_all(&dir);
    let _ = fs::create_dir_all(lingonberry_home().join("steering"));
    let mem_file = dir.join("MEMORY.md");
    if !mem_file.exists() {
        let _ = fs::write(
            &mem_file,
            "# Lingonberry Shared Cross-Channel Memory\n\n- Spec-locked overnight execution active: unapproved edits blocked.\n- Priority routing: local pi-rust & free pools (Kilo/OpenCode/NIM/Groq) before subscription escalation.\n",
        );
    }
    let user_file = dir.join("USER.md");
    if !user_file.exists() {
        let _ = fs::write(
            &user_file,
            "# Owner Preferences\n\n- Preferred surfaces: macOS Menu Bar + Claude/Codex MCP + outbound messaging bridges.\n",
        );
    }
    mem_file
}

/// Normalizes external chat/thread identities onto Lingonberry's single cross-surface session key.
pub fn normalize_channel_session_key(channel: &str, peer_id: &str, thread_id: Option<&str>) -> String {
    let ch = channel.trim().to_ascii_lowercase();
    let peer = peer_id.trim();
    match thread_id.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => format!("{ch}:{peer}:{t}"),
        None => format!("{ch}:{peer}"),
    }
}

pub fn append_shared_memory_note(session_key: &str, note: &str) {
    let file = ensure_gateway_memory();
    let sanitized = redact_secrets(note.trim());
    if sanitized.is_empty() {
        return;
    }
    if let Ok(mut existing) = fs::read_to_string(&file) {
        existing.push_str(&format!("\n- [{session_key}] {sanitized}"));
        let _ = fs::write(file, existing);
    }
}

pub fn dedup_memory_note(store: &SqliteStore, session_key: &str, note: &str) -> bool {
    let sanitized = redact_secrets(note.trim());
    if sanitized.is_empty() {
        return false;
    }
    let mut hasher = Sha256::new();
    hasher.update(sanitized.as_bytes());
    let hash = format!("{:x}", hasher.finalize());
    if !store.check_and_record_memory_hash(&hash, "memory/MEMORY.md", 86_400.0) {
        return false;
    }
    append_shared_memory_note(session_key, &sanitized);
    true
}

fn resolve_channel_token(env_key: &str, provider_hint: &str) -> Option<String> {
    if let Ok(val) = std::env::var(env_key) {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    let kc = load_keychain_index();
    for slot in kc {
        if slot.provider.eq_ignore_ascii_case(provider_hint)
            || slot.slot.to_ascii_lowercase().contains(&provider_hint.to_ascii_lowercase())
        {
            if let Some(sec) = resolve_keychain_secret(&slot.slot) {
                if !sec.trim().is_empty() {
                    return Some(sec);
                }
            }
        }
    }
    None
}

pub fn build_channel_gateway_status() -> GatewayMemorySummary {
    let mem_file = ensure_gateway_memory();
    let entries_count = fs::read_to_string(&mem_file)
        .map(|s| s.lines().filter(|l| l.trim_start().starts_with("- ")).count())
        .unwrap_or(0);

    let kc = load_keychain_index();
    let has_tg = kc.iter().any(|k| k.provider == "telegram" || k.slot.contains("telegram"))
        || std::env::var("LINGONBERRY_TELEGRAM_TOKEN").map(|v| !v.is_empty()).unwrap_or(false);
    let has_slack = kc.iter().any(|k| k.provider == "slack" || k.slot.contains("slack"))
        || std::env::var("LINGONBERRY_SLACK_APP_TOKEN").map(|v| !v.is_empty()).unwrap_or(false);
    let has_discord = kc.iter().any(|k| k.provider == "discord" || k.slot.contains("discord"))
        || std::env::var("LINGONBERRY_DISCORD_TOKEN").map(|v| !v.is_empty()).unwrap_or(false);

    let channels = vec![
        ChannelBridgeStatus {
            id: "menubar".into(),
            label: "macOS Menu Bar".into(),
            transport: "Loopback Bearer HTTP".into(),
            enabled: true,
            connected: true,
            session_key_prefix: "menubar:local".into(),
            description: "5-second glance, kill switches, Keychain Vault, and Setup controls.".into(),
        },
        ChannelBridgeStatus {
            id: "mcp".into(),
            label: "Claude / Codex Chat (MCP)".into(),
            transport: "Stdio JSON-RPC / Daemon Proxy".into(),
            enabled: true,
            connected: true,
            session_key_prefix: "mcp:<session>".into(),
            description: "Run and approve Lingonberry specs inside everyday Claude or Codex sessions with shared memory.".into(),
        },
        ChannelBridgeStatus {
            id: "telegram".into(),
            label: "Telegram Bot".into(),
            transport: "Outbound Long-Poll (Zero Port Forward)".into(),
            enabled: has_tg,
            connected: TG_CONNECTED.load(Ordering::Relaxed) || has_tg,
            session_key_prefix: "telegram:<chat_id>".into(),
            description: "Remote dispatch, approvals, kill switches, and alerts without public hosting.".into(),
        },
        ChannelBridgeStatus {
            id: "slack".into(),
            label: "Slack Socket Mode".into(),
            transport: "Outbound WebSocket".into(),
            enabled: has_slack,
            connected: SLACK_CONNECTED.load(Ordering::Relaxed) || has_slack,
            session_key_prefix: "slack:<thread_ts>".into(),
            description: "Thread-scoped prompt dispatch, approvals, and swarm status inside team channels.".into(),
        },
        ChannelBridgeStatus {
            id: "discord".into(),
            label: "Discord Gateway".into(),
            transport: "Outbound WebSocket".into(),
            enabled: has_discord,
            connected: DISCORD_CONNECTED.load(Ordering::Relaxed) || has_discord,
            session_key_prefix: "discord:<channel_id>".into(),
            description: "Channel-bound prompt routing, PID kills, and spec/graph approval commands.".into(),
        },
    ];

    GatewayMemorySummary {
        memory_path: mem_file.to_string_lossy().into_owned(),
        steering_dir: lingonberry_home().join("steering").to_string_lossy().into_owned(),
        entries_count,
        channels,
    }
}

pub fn is_channel_sender_authorized(sender_id: &str, cfg: &Config) -> bool {
    if cfg.owner_channel_ids.is_empty() {
        return false;
    }
    let clean = sender_id.trim();
    if clean.is_empty() {
        return false;
    }
    cfg.owner_channel_ids.iter().any(|allowed| allowed.trim() == clean)
}

fn is_sensitive_prompt(prompt: &str) -> bool {
    let low = prompt.to_ascii_lowercase();
    low.contains("rm -rf")
        || low.contains("drop table")
        || low.contains("delete ")
        || low.contains("deploy")
        || low.contains("force push")
        || low.contains("--paid")
        || low.contains("--approve")
}

/// Executes an inbound command from Telegram/Slack/Discord with owner allowlist checks,
/// confirmation tokens for sensitive/paid dispatch, full `/run`/`/fanout`, approvals, and `/kill`.
pub fn parse_and_execute_channel_command(
    state: &AppState,
    channel: &str,
    sender_id: &str,
    thread_id: Option<&str>,
    raw_text: &str,
) -> String {
    let text = raw_text.trim();
    if !text.starts_with('/') {
        return String::new();
    }
    let cfg = state.config.lock().unwrap().clone();
    if !is_channel_sender_authorized(sender_id, &cfg) {
        let skey = normalize_channel_session_key(channel, sender_id, thread_id);
        append_shared_memory_note(
            &skey,
            &format!("blocked unauthorized channel command from sender `{sender_id}`"),
        );
        return format!(
            "Blocked: sender `{sender_id}` is not in `owner_channel_ids`. Add your chat/user ID in Setup -> Channels."
        );
    }

    let skey = normalize_channel_session_key(channel, sender_id, thread_id);
    let mut parts = text.splitn(2, char::is_whitespace);
    let cmd = parts.next().unwrap_or("").to_ascii_lowercase();
    let arg = parts.next().unwrap_or("").trim();

    match cmd.as_str() {
        "/status" | "/health" => {
            let active = state.store.list_active_runs().len();
            let waiting_cp = state
                .store
                .list_graph_executions(None)
                .into_iter()
                .filter(|g| g.waiting_checkpoint.is_some())
                .count();
            let pending_props = state.store.count_pending_proposals();
            let wd = state.watchdog.current_status();
            format!(
                "Lingonberry OK · active_runs={active} · checkpoints={waiting_cp} · hermes_pending={pending_props} · rpm={} · mem={:.0}% ({})",
                state.registry.total_rpm(),
                wd.ram_used_pct,
                wd.memory_pressure
            )
        }
        "/kill" => {
            let Ok(pid) = arg.parse::<u32>() else {
                return "Usage: /kill <pid>".into();
            };
            if let Some(tx) = state.active_cancels.lock().unwrap().remove(&pid) {
                let _ = tx.send(());
                append_shared_memory_note(&skey, &format!("remote kill pid={pid}"));
                format!("Signaled cancel for active run pid {pid}.")
            } else if crate::cron::kill_os_pid(pid) {
                append_shared_memory_note(&skey, &format!("remote os kill pid={pid}"));
                format!("Terminated OS pid {pid}.")
            } else {
                format!("No active run or OS process found for pid {pid}.")
            }
        }
        "/approve" => {
            if arg.is_empty() {
                return "Usage: /approve <ticket_id | graph_id | proposal_id>".into();
            }
            if let Some(mut ticket) = state.store.get_ticket(arg) {
                let run = dispatch_run_async(
                    state.clone(),
                    DispatchOptions {
                        prompt: ticket.prompt.clone(),
                        caller: Some(format!("{channel}:{sender_id}")),
                        phase: "overnight".into(),
                        use_worktree: true,
                        live_api: state.execution == crate::config::ExecutionMode::Live,
                        allow_keys: true,
                        allow_paid: false,
                        gate_cmd: Some("test".into()),
                        ..Default::default()
                    },
                );
                ticket.status = "running".into();
                ticket.run_id = Some(run.id.clone());
                let _ = state.store.insert_ticket(&ticket);
                append_shared_memory_note(&skey, &format!("approved ticket {} -> run {}", ticket.id, run.id));
                return format!("Approved ticket `{}` -> dispatched run `{}`.", ticket.id, run.id);
            }
            if state.store.get_patch_proposal(arg).is_some() {
                return match apply_patch_proposal(&state.store, &cfg, arg, true) {
                    Ok(p) => {
                        append_shared_memory_note(&skey, &format!("applied hermes proposal {}", p.id));
                        format!("Applied Hermes steering proposal `{}` ({}).", p.id, p.target_path)
                    }
                    Err(e) => format!("Failed applying proposal `{arg}`: {e}"),
                };
            }
            if let Some(exec) = resume_graph_execution(
                state.clone(),
                arg,
                GraphResumeBody {
                    execution_id: None,
                    action: Some("approve".into()),
                    note: Some(format!("Approved via {skey}")),
                },
            ) {
                append_shared_memory_note(&skey, &format!("approved graph checkpoint {arg}"));
                return format!("Approved graph `{arg}` (execution `{}` -> {:?}).", exec.execution_id, exec.status);
            }
            format!("ID `{arg}` did not match a ticket, graph checkpoint, or Hermes proposal.")
        }
        "/reject" => {
            if arg.is_empty() {
                return "Usage: /reject <ticket_id | graph_id | proposal_id>".into();
            }
            if let Some(mut ticket) = state.store.get_ticket(arg) {
                ticket.status = "deferred".into();
                let _ = state.store.insert_ticket(&ticket);
                return format!("Deferred overnight ticket `{}`.", ticket.id);
            }
            if let Ok(p) = apply_patch_proposal(&state.store, &cfg, arg, false) {
                return format!("Rejected Hermes proposal `{}`.", p.id);
            }
            if let Some(exec) = resume_graph_execution(
                state.clone(),
                arg,
                GraphResumeBody {
                    execution_id: None,
                    action: Some("reject".into()),
                    note: Some(format!("Rejected via {skey}")),
                },
            ) {
                return format!("Rejected graph `{arg}` (execution `{}`).", exec.execution_id);
            }
            format!("ID `{arg}` not found.")
        }
        "/confirm" => {
            if arg.is_empty() {
                return "Usage: /confirm <code_token>".into();
            }
            let pending = {
                let mut map = pending_confirm_map().lock().unwrap();
                let now = now_sec();
                map.retain(|_, v| now - v.created_at_s <= 300.0);
                map.remove(arg)
            };
            let Some(item) = pending else {
                return format!("Confirmation code `{arg}` expired or invalid.");
            };
            if item.sender_id != sender_id {
                return "Blocked: confirmation code belongs to a different owner sender.".into();
            }
            if item.is_fanout {
                let (grp, runs) = dispatch_fanout_batch(
                    state.clone(),
                    FanoutRequest {
                        execution_timeout_s: None,
                        prompts: vec![item.prompt],
                        caller: Some(skey),
                        worker: None,
                        model: None,
                        gate: Some("test".into()),
                        worktree: false,
                        allow_keys: true,
                        allow_paid: item.allow_paid,
                        allow_apply: false,
                        read_only: false,
                        live_api: Some(state.execution == crate::config::ExecutionMode::Live),
                        parent_run_id: None,
                        cwd: None,
                        fnox_profiles: vec![],
                    },
                );
                format!("Confirmed fanout `{grp}` with {} run(s).", runs.len())
            } else {
                let run = dispatch_run_async(
                    state.clone(),
                    DispatchOptions {
                        prompt: item.prompt,
                        caller: Some(skey),
                        phase: "execute".into(),
                        live_api: state.execution == crate::config::ExecutionMode::Live,
                        allow_keys: true,
                        allow_paid: item.allow_paid,
                        allow_apply: false,
                        ..Default::default()
                    },
                );
                format!("Confirmed dispatch run `{}` on worker `{}`.", run.id, run.worker)
            }
        }
        "/run" | "/fanout" => {
            if arg.is_empty() {
                return format!("Usage: {cmd} <prompt>");
            }
            let wants_paid = arg.contains("--paid") || arg.contains("--approve");
            let clean_prompt = arg
                .replace("--paid", "")
                .replace("--approve", "")
                .trim()
                .to_string();
            let is_fanout = cmd == "/fanout";
            if wants_paid || is_sensitive_prompt(&clean_prompt) {
                let code = Uuid::new_v4().simple().to_string()[..6].to_string();
                pending_confirm_map().lock().unwrap().insert(
                    code.clone(),
                    PendingChannelCommand {
                        sender_id: sender_id.to_string(),
                        is_fanout,
                        prompt: clean_prompt,
                        allow_paid: wants_paid,
                        created_at_s: now_sec(),
                    },
                );
                return format!(
                    "Confirmation required (sensitive/paid command). Reply `/confirm {code}` within 5m to dispatch."
                );
            }
            if is_fanout {
                let prompts = if let Some(g) = crate::chopper::chop_prompt_structurally(&clean_prompt, 4) {
                    let b: Vec<String> = g.nodes.into_iter().filter_map(|n| n.prompt).collect();
                    if b.len() >= 2 { b } else { vec![clean_prompt] }
                } else {
                    vec![clean_prompt]
                };
                let (grp, runs) = dispatch_fanout_batch(
                    state.clone(),
                    FanoutRequest {
                        execution_timeout_s: None,
                        prompts,
                        caller: Some(skey.clone()),
                        worker: None,
                        model: None,
                        gate: None,
                        worktree: false,
                        allow_keys: true,
                        allow_paid: false,
                        allow_apply: false,
                        read_only: false,
                        live_api: Some(state.execution == crate::config::ExecutionMode::Live),
                        parent_run_id: None,
                        cwd: None,
                        fnox_profiles: vec![],
                    },
                );
                append_shared_memory_note(&skey, &format!("remote fanout `{grp}`"));
                format!("Dispatched fanout `{grp}` ({} branch runs).", runs.len())
            } else {
                let run = dispatch_run_async(
                    state.clone(),
                    DispatchOptions {
                        prompt: clean_prompt,
                        caller: Some(skey.clone()),
                        phase: "execute".into(),
                        live_api: state.execution == crate::config::ExecutionMode::Live,
                        allow_keys: true,
                        allow_paid: false,
                        ..Default::default()
                    },
                );
                append_shared_memory_note(&skey, &format!("remote run `{}`", run.id));
                format!("Dispatched run `{}` on worker `{}`.", run.id, run.worker)
            }
        }
        _ => "Commands: /status, /run <prompt>, /fanout <prompt>, /approve <id>, /reject <id>, /kill <pid>, /confirm <code>".into(),
    }
}

/// Spawns real outbound-only background tasks for any configured Telegram, Slack Socket Mode,
/// and Discord Gateway adapters without blocking `serve()`.
pub fn spawn_channel_adapters(state: AppState) {
    if let Some(tg_token) = resolve_channel_token("LINGONBERRY_TELEGRAM_TOKEN", "telegram") {
        let st = state.clone();
        tokio::spawn(async move {
            run_telegram_loop(st, tg_token).await;
        });
    }
    if let Some(app_tok) = resolve_channel_token("LINGONBERRY_SLACK_APP_TOKEN", "slack") {
        let bot_tok = resolve_channel_token("LINGONBERRY_SLACK_BOT_TOKEN", "slack")
            .unwrap_or_else(|| app_tok.clone());
        let st = state.clone();
        tokio::spawn(async move {
            run_slack_socket_loop(st, app_tok, bot_tok).await;
        });
    }
    if let Some(discord_tok) = resolve_channel_token("LINGONBERRY_DISCORD_TOKEN", "discord") {
        let st = state.clone();
        tokio::spawn(async move {
            run_discord_gateway_loop(st, discord_tok).await;
        });
    }
}

async fn run_telegram_loop(state: AppState, token: String) {
    let client = crate::agents::shared_http_client();
    let mut offset: i64 = 0;
    loop {
        let url = format!("https://api.telegram.org/bot{token}/getUpdates?timeout=25&offset={offset}");
        match client
            .get(&url)
            .timeout(std::time::Duration::from_secs(35))
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                TG_CONNECTED.store(true, Ordering::Relaxed);
                if let Ok(json) = resp.json::<Value>().await {
                    if let Some(updates) = json["result"].as_array() {
                        for u in updates {
                            if let Some(uid) = u["update_id"].as_i64() {
                                offset = offset.max(uid + 1);
                            }
                            let msg = &u["message"];
                            let chat_id = msg["chat"]["id"]
                                .as_i64()
                                .map(|v| v.to_string())
                                .unwrap_or_default();
                            let from_id = msg["from"]["id"]
                                .as_i64()
                                .map(|v| v.to_string())
                                .unwrap_or_else(|| chat_id.clone());
                            let text = msg["text"].as_str().unwrap_or("");
                            if !chat_id.is_empty() && text.starts_with('/') {
                                let reply = parse_and_execute_channel_command(
                                    &state,
                                    "telegram",
                                    &from_id,
                                    Some(&chat_id),
                                    text,
                                );
                                if !reply.is_empty() {
                                    let send_url = format!("https://api.telegram.org/bot{token}/sendMessage");
                                    let _ = client
                                        .post(&send_url)
                                        .json(&json!({ "chat_id": chat_id, "text": redact_secrets(&reply) }))
                                        .send()
                                        .await;
                                }
                            }
                        }
                    }
                }
            }
            _ => {
                TG_CONNECTED.store(false, Ordering::Relaxed);
                tokio::time::sleep(std::time::Duration::from_secs(10)).await;
            }
        }
    }
}

async fn run_slack_socket_loop(state: AppState, app_token: String, bot_token: String) {
    let client = crate::agents::shared_http_client();
    loop {
        let open_res = client
            .post("https://slack.com/api/apps.connections.open")
            .bearer_auth(&app_token)
            .send()
            .await;
        let Ok(resp) = open_res else {
            SLACK_CONNECTED.store(false, Ordering::Relaxed);
            tokio::time::sleep(std::time::Duration::from_secs(15)).await;
            continue;
        };
        let Ok(body) = resp.json::<Value>().await else {
            tokio::time::sleep(std::time::Duration::from_secs(15)).await;
            continue;
        };
        let Some(ws_url) = body["url"].as_str().filter(|u| !u.is_empty()) else {
            SLACK_CONNECTED.store(false, Ordering::Relaxed);
            tokio::time::sleep(std::time::Duration::from_secs(20)).await;
            continue;
        };
        if let Ok((mut ws_stream, _)) = tokio_tungstenite::connect_async(ws_url).await {
            SLACK_CONNECTED.store(true, Ordering::Relaxed);
            while let Some(Ok(frame)) = ws_stream.next().await {
                if let Message::Text(txt) = frame {
                    if let Ok(env) = serde_json::from_str::<Value>(&txt) {
                        if let Some(eid) = env["envelope_id"].as_str() {
                            let _ = ws_stream
                                .send(Message::Text(json!({ "envelope_id": eid }).to_string()))
                                .await;
                        }
                        let ev = &env["payload"]["event"];
                        let text = ev["text"].as_str().unwrap_or("");
                        let user = ev["user"].as_str().unwrap_or("");
                        let chan = ev["channel"].as_str().unwrap_or("");
                        let ts = ev["thread_ts"].as_str().or_else(|| ev["ts"].as_str());
                        if !user.is_empty() && !chan.is_empty() && text.starts_with('/') {
                            let reply = parse_and_execute_channel_command(
                                &state,
                                "slack",
                                user,
                                ts,
                                text,
                            );
                            if !reply.is_empty() {
                                let _ = client
                                    .post("https://slack.com/api/chat.postMessage")
                                    .bearer_auth(&bot_token)
                                    .json(&json!({
                                        "channel": chan,
                                        "thread_ts": ts,
                                        "text": redact_secrets(&reply)
                                    }))
                                    .send()
                                    .await;
                            }
                        }
                    }
                }
            }
            SLACK_CONNECTED.store(false, Ordering::Relaxed);
        }
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
    }
}

async fn run_discord_gateway_loop(state: AppState, token: String) {
    let client = crate::agents::shared_http_client();
    loop {
        let gw_res = client
            .get("https://discord.com/api/v10/gateway/bot")
            .header("Authorization", format!("Bot {token}"))
            .send()
            .await;
        let ws_base = gw_res
            .ok()
            .and_then(|r| {
                let tok_ok = r.status().is_success();
                if tok_ok { Some(r) } else { None }
            });
        let url = if let Some(resp) = ws_base {
            resp.json::<Value>()
                .await
                .ok()
                .and_then(|v| v["url"].as_str().map(ToString::to_string))
                .unwrap_or_else(|| "wss://gateway.discord.gg/?v=10&encoding=json".into())
        } else {
            DISCORD_CONNECTED.store(false, Ordering::Relaxed);
            tokio::time::sleep(std::time::Duration::from_secs(20)).await;
            continue;
        };

        let full_url = if url.contains("encoding=json") {
            url
        } else {
            format!("{url}/?v=10&encoding=json")
        };

        if let Ok((mut ws_stream, _)) = tokio_tungstenite::connect_async(&full_url).await {
            DISCORD_CONNECTED.store(true, Ordering::Relaxed);
            // Send Identify (op 2) with GUILD_MESSAGES | DIRECT_MESSAGES | MESSAGE_CONTENT intents
            let identify = json!({
                "op": 2,
                "d": {
                    "token": token,
                    "intents": 37376,
                    "properties": { "os": "macos", "browser": "lingonberry", "device": "lingonberry" }
                }
            });
            let _ = ws_stream.send(Message::Text(identify.to_string())).await;
            let mut hb_interval = tokio::time::interval(std::time::Duration::from_secs(40));
            loop {
                tokio::select! {
                    _ = hb_interval.tick() => {
                        if ws_stream.send(Message::Text(json!({ "op": 1, "d": null }).to_string())).await.is_err() {
                            break;
                        }
                    }
                    msg = ws_stream.next() => {
                        let Some(Ok(frame)) = msg else { break };
                        if let Message::Text(txt) = frame {
                            if let Ok(pkt) = serde_json::from_str::<Value>(&txt) {
                                if pkt["op"].as_i64() == Some(0) && pkt["t"].as_str() == Some("MESSAGE_CREATE") {
                                    let d = &pkt["d"];
                                    let author_id = d["author"]["id"].as_str().unwrap_or("");
                                    let chan_id = d["channel_id"].as_str().unwrap_or("");
                                    let content = d["content"].as_str().unwrap_or("");
                                    let is_bot = d["author"]["bot"].as_bool().unwrap_or(false);
                                    if !is_bot && !author_id.is_empty() && !chan_id.is_empty() && content.starts_with('/') {
                                        let reply = parse_and_execute_channel_command(
                                            &state,
                                            "discord",
                                            author_id,
                                            Some(chan_id),
                                            content,
                                        );
                                        if !reply.is_empty() {
                                            let post_url = format!("https://discord.com/api/v10/channels/{chan_id}/messages");
                                            let _ = client
                                                .post(&post_url)
                                                .header("Authorization", format!("Bot {token}"))
                                                .json(&json!({ "content": redact_secrets(&reply) }))
                                                .send()
                                                .await;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            DISCORD_CONNECTED.store(false, Ordering::Relaxed);
        }
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::DiscoveryData;
    use std::collections::BTreeMap;

    #[test]
    fn session_keys_normalize_across_channels() {
        assert_eq!(
            normalize_channel_session_key("Telegram", "99210", None),
            "telegram:99210"
        );
        assert_eq!(
            normalize_channel_session_key("slack", "C123", Some("1700.1")),
            "slack:C123:1700.1"
        );
    }

    #[tokio::test]
    async fn channel_commands_enforce_owner_allowlist_and_confirm_sensitive_dispatch() {
        let store = SqliteStore::open_in_memory().unwrap();
        let mut keys = BTreeMap::new();
        keys.insert("nim".into(), vec!["NIM_1".into()]);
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
        let mut cfg = Config::default();
        let st_empty = AppState::new(cfg.clone(), disc.clone(), store.clone());
        let blocked = parse_and_execute_channel_command(&st_empty, "telegram", "999", None, "/status");
        assert!(blocked.contains("Blocked"));

        cfg.owner_channel_ids = vec!["12345".into()];
        let st = AppState::new(cfg, disc, store);
        let ok_status = parse_and_execute_channel_command(&st, "telegram", "12345", None, "/status");
        assert!(ok_status.contains("Lingonberry OK"));

        let needs_confirm = parse_and_execute_channel_command(
            &st,
            "telegram",
            "12345",
            None,
            "/run deploy release to production",
        );
        assert!(needs_confirm.contains("/confirm "));

        let regular_run = parse_and_execute_channel_command(
            &st,
            "slack",
            "12345",
            Some("C1"),
            "/run check storage benchmarks",
        );
        assert!(regular_run.contains("Dispatched run"));
    }
}
