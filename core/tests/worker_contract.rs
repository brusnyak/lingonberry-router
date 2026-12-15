//! Deterministic contract fixtures, NOT evidence that real upstream providers work.
//! Each row goes through production dispatch, execution, gate and SQLite paths.
use axum::{routing::post, Json, Router};
use lingonberry_core::{
    config::{Config, CustomAgent},
    mcp::handle_mcp_request,
    server::{dispatch_run_async, AppState, DispatchOptions},
    storage::SqliteStore,
    types::{Agent, DiscoveryData, KeychainSlotMeta, Provider, Run, RunState},
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, os::unix::fs::PermissionsExt, path::Path, sync::{Arc, Mutex}, time::{Duration, Instant}};
use tempfile::tempdir;

fn fixture_binary(dir: &Path, name: &str) -> String {
    let path = dir.join(name);
    // Capture arguments so a passing exit alone cannot hide a missing prompt.
    fs::write(&path, "#!/bin/sh\nprintf '%s\\n' \"$@\" >> invocations\ncase \"$*\" in *fixture-fail*) exit 7;; *fixture-slow*) sleep 0.3;; esac\nprintf 'contract fixture completed\\n'\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path.to_string_lossy().into_owned()
}

fn discovery() -> DiscoveryData {
    DiscoveryData { agents: vec![], keys: BTreeMap::new(), providers: BTreeMap::new(), library_dirs: vec![], ssh_hosts: vec![], git_projects: vec![], browsers: vec![], stores: vec![], keychain_slots: vec![] }
}

fn config() -> Config {
    let mut cfg = Config::default();
    cfg.user_asset_roots.clear();
    cfg.skill_vault_paths.clear();
    cfg.recall_injection = false;
    cfg
}


// Unknown compatible providers declare their model/tier through ordinary metadata;
// no built-in provider catalog or NVIDIA defaults participate in these fixtures.
fn compatible_provider(disc: &mut DiscoveryData, provider: &str, slot: &str, base_url: String) {
    assert!(lingonberry_core::discovery::known_provider(provider).is_none());
    disc.keys.insert(provider.into(), vec![slot.into()]);
    disc.providers.insert(provider.into(), Provider { id: provider.into(), base_url: base_url.clone(), style: Some("openai".into()) });
    disc.keychain_slots.push(KeychainSlotMeta {
        slot: slot.into(), provider: provider.into(), label: "synthetic contract fixture".into(),
        cost_tier: "free_tier".into(), rpm_limit: None, base_url: Some(base_url), model: Some("contract-generic-model".into()),
    });
    assert!(lingonberry_core::discovery::provider_supports_model(provider, "contract-generic-model", disc));
}

async fn terminal(state: &AppState, id: &str) -> Run {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let run = state.store.get_run(id).expect("admitted run is durable before execution");
        if !matches!(run.state, RunState::Running | RunState::Leased) { return run; }
        assert!(Instant::now() < deadline, "fixture exceeded deadline: {run:?}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn persisted(db: &Path, run: &Run) {
    // A second SQLite connection proves observers see the terminal record and receipt.
    let reopened = SqliteStore::open_path(db).unwrap();
    let saved = reopened.get_run(&run.id).unwrap();
    assert_eq!(saved.state, run.state);
    assert_eq!(saved.worker, run.worker);
    assert_eq!(saved.prompt, run.prompt);
    assert_eq!(saved.gate_passed, run.gate_passed);
    let receipt_id = saved.receipt_id.as_deref().expect("every admitted run has a receipt");
    assert!(reopened.get_receipt(receipt_id).is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn worker_independent_acceptance_matrix() {
    let dir = tempdir().unwrap();
    // This integration binary contains one test: environment is isolated from other binaries.
    std::env::set_var("LINGONBERRY_HOME", dir.path().join("router-home"));
    let db = dir.path().join("contract.db");
    let mut cfg = config();
    let mut disc = discovery();
    for name in ["codex", "claude", "opencode", "omp", "kilo"] {
        disc.agents.push(Agent { id: name.into(), path: Some(fixture_binary(dir.path(), name)) });
    }
    cfg.custom_agents.push(CustomAgent {
        id: "contract-custom".into(), bin: fixture_binary(dir.path(), "custom-fixture"),
        args: vec!["--task".into(), "{prompt}".into()], write_access: true,
        pin_only: true, ..Default::default()
    });
    let state = AppState::new(cfg, disc, SqliteStore::open_path(&db).unwrap());
    let mut operations = 0;
    for worker in ["codex", "claude", "opencode", "omp", "kilo", "contract-custom"] {
        for (gate, expected) in [("true", RunState::Done), ("false", RunState::Failed), ("none", RunState::Unverified)] {
            let prompt = format!("contract fixture {worker} gate {gate}");
            let initial = dispatch_run_async(state.clone(), DispatchOptions {
                prompt: prompt.clone(), worker_id: Some(worker.into()),
                cwd: Some(dir.path().to_string_lossy().into_owned()),
                sandbox_tier: Some("worktree_only".into()), gate_cmd: Some(gate.into()),
                execution_timeout_s: Some(5), ..Default::default()
            });
            let run = terminal(&state, &initial.id).await;
            assert_eq!(run.state, expected, "worker={worker}, gate={gate}: {:?}", run.error);
            assert_eq!(run.worker, worker);
            assert!(run.output.as_deref().unwrap_or_default().contains("contract fixture completed"));
            assert!(fs::read_to_string(dir.path().join("invocations")).unwrap().contains(&prompt), "adapter lost prompt: {worker}");
            if gate != "none" {
                assert_eq!(run.gate_passed, Some(gate == "true"));
                let prompt = &run.cooked.as_ref().unwrap().cooked_prompt;
                assert!(prompt.contains(&format!("Required verification gate: {gate}")),
                    "every writable adapter must receive the caller's actual gate");
                let receipt = state.store.get_receipt(run.receipt_id.as_deref().unwrap()).unwrap();
                assert_eq!(&receipt.cooked.as_ref().unwrap().cooked_prompt, prompt);
            }
            persisted(&db, &run);
            operations += 1;
        }
    }

    // MCP must preserve input order even when branch completion order differs,
    // and mixed success must never become batch success.
    let response = handle_mcp_request(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
        "params":{"name":"lb_fanout","arguments":{
            "prompts":["fixture-slow first", "fixture-fail second", "fixture-fast third"],
            "worker":"contract-custom", "cwd":dir.path(), "worktree":false,
            "gate":"true", "wait_ms":10000,"execution_timeout_s":5
        }}}), &state).await;
    let batch: Value = serde_json::from_str(response["result"]["content"][0]["text"].as_str().expect("MCP tool payload")).unwrap();
    assert_eq!(batch["ok"], false, "{batch}");
    assert_eq!(batch["failed_count"], 1, "{batch}");
    let members = batch["runs"].as_array().expect("one result per branch");
    assert_eq!(members.len(), 3);
    let mut group = None;
    for (index, prompt) in ["fixture-slow first", "fixture-fail second", "fixture-fast third"].iter().enumerate() {
        let run = terminal(&state, members[index]["id"].as_str().unwrap()).await;
        assert_eq!(&run.prompt, prompt);
        assert_eq!(run.state, if index == 1 { RunState::Failed } else { RunState::Done }, "{run:?}");
        assert!(run.fanout_group.is_some());
        if let Some(ref expected) = group { assert_eq!(run.fanout_group.as_ref(), Some(expected)); }
        else { group = run.fanout_group.clone(); }
        persisted(&db, &run);
        operations += 1;
    }

    // A local HTTP server exercises the real OpenAI-compatible transport without
    // sending credentials or context to an external service. Packet dispatch has
    // no host tools and deliberately cannot claim gated completion.
    let requests = Arc::new(Mutex::new(Vec::<Value>::new()));
    let captured = requests.clone();
    let app = Router::new().route("/v1/chat/completions", post(move |Json(body): Json<Value>| {
        let captured = captured.clone();
        async move {
            captured.lock().unwrap().push(body.clone());
            let content = body["messages"][0]["content"].as_str().unwrap_or_default();
            let (message, finish) = if content.contains("fixture-empty") { ("", "stop") }
                else if content.contains("fixture-truncated") { ("partial fixture", "length") }
                else { ("local API fixture completed", "stop") };
            Json(json!({"choices":[{"message":{"content":message},"finish_reason":finish}]}))
        }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let disc = discovery();
    let attachment = dir.path().join("fixture-input.txt");
    fs::write(&attachment, "public synthetic input").unwrap();
    for (index, outcome) in ["fixture-ok", "fixture-empty", "fixture-truncated"].into_iter().enumerate() {
        // Independent packet rows use independent synthetic key slots: an error
        // legitimately cools its key, which must not suppress the next fixture.
        let slot = format!("WORKER_CONTRACT_PACKET_{index}");
        std::env::set_var(&slot, "synthetic-local-contract-key");
        let mut row_discovery = disc.clone();
        compatible_provider(&mut row_discovery, "contract-api", &slot, format!("http://127.0.0.1:{port}/v1"));
        let api = AppState::new(config(), row_discovery, SqliteStore::open_path(&db).unwrap());
        let initial = dispatch_run_async(api.clone(), DispatchOptions {
            prompt: format!("contract packet {outcome}"), worker_id: Some("pi:contract-api".into()),
            model_override: Some("contract-generic-model".into()),
            read_only: true, reference_files: vec![attachment.canonicalize().unwrap()],
            cwd: Some(dir.path().to_string_lossy().into_owned()),
            allow_keys: true, live_api: true, execution_timeout_s: Some(5), ..Default::default()
        });
        let run = terminal(&api, &initial.id).await;
        if outcome == "fixture-ok" {
            assert_eq!(run.state, RunState::Unverified, "API prose cannot prove completion: {run:?}");
            assert!(run.output.as_deref().unwrap().contains("local API fixture completed"));
        } else { assert!(!matches!(run.state, RunState::Done | RunState::Unverified), "{run:?}"); }
        assert_eq!(run.worker, "pi:contract-api");
        assert_eq!(run.provider.as_deref(), Some("contract-api"));
        assert_eq!(run.model.as_deref(), Some("contract-generic-model"));
        assert_eq!(run.sandbox_tier.as_deref(), Some("data_only_api"));
        assert!(run.os_pid.is_none());
        persisted(&db, &run);
        operations += 1;
    }
    server.abort();
    let _ = server.await;
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 3, "packet errors must not retry");
    for request in requests.iter() { assert!(request.get("tools").is_none()); }
    // Shared recovery must retain two independent records instead of changing
    // the failed run's provider. Both endpoints are arbitrary compatible APIs.
    let retry_requests = Arc::new(Mutex::new(Vec::<(String, Value)>::new()));
    let mut retry_app = Router::new();
    for provider in ["contract-retry-a", "contract-retry-b"] {
        let captured = retry_requests.clone();
        retry_app = retry_app.route(&format!("/{provider}/v1/chat/completions"), post(move |Json(body): Json<Value>| {
            let captured = captured.clone();
            async move {
                let mut requests = captured.lock().unwrap();
                requests.push((provider.into(), body));
                if requests.len() == 1 {
                    (axum::http::StatusCode::BAD_GATEWAY, Json(json!({"error":"fixture transient unavailable"})))
                } else {
                    (axum::http::StatusCode::OK, Json(json!({"choices":[{"message":{"content":"compatible API recovery fixture completed"},"finish_reason":"stop"}]})))
                }
            }
        }));
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let retry_port = listener.local_addr().unwrap().port();
    let retry_server = tokio::spawn(async move { axum::serve(listener, retry_app).await.unwrap() });
    let mut retry_discovery = discovery();
    for (provider, slot) in [("contract-retry-a", "WORKER_CONTRACT_RETRY_A"), ("contract-retry-b", "WORKER_CONTRACT_RETRY_B")] {
        std::env::set_var(slot, "synthetic-local-retry-key");
        compatible_provider(&mut retry_discovery, provider, slot, format!("http://127.0.0.1:{retry_port}/{provider}/v1"));
    }
    let recovery = AppState::new(config(), retry_discovery.clone(), SqliteStore::open_path(&db).unwrap());
    let initial = dispatch_run_async(recovery.clone(), DispatchOptions {
        prompt: "contract fixture recovery".into(),
        model_override: Some("contract-generic-model".into()), read_only: true,
        cwd: Some(dir.path().to_string_lossy().into_owned()),
        sandbox_tier: Some("worktree_only".into()), gate_cmd: Some("none".into()),
        allow_keys: true, live_api: true, execution_timeout_s: Some(5), ..Default::default()
    });
    let deadline = Instant::now() + Duration::from_secs(15);
    let replacement = loop {
        let result = recovery.get_run_result(&initial.id).expect("submitted recovery record");
        if !matches!(result.state, RunState::Running | RunState::Leased) { break result; }
        assert!(Instant::now() < deadline, "recovery exceeded deadline: {result:?}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    let original = recovery.store.get_run(&initial.id).unwrap();
    assert_eq!(original.failure_class.as_deref(), Some("provider_502"), "{original:?}");
    assert_eq!(original.state, RunState::Escalated);
    assert_eq!(replacement.state, RunState::Unverified, "{replacement:?}");
    assert_ne!(replacement.id, original.id);
    assert_ne!(replacement.worker, original.worker);
    assert_eq!(replacement.failover_from.as_deref(), Some(original.worker.as_str()));
    assert!(original.steps.iter().any(|step| step.stage == "failover" && step.detail.contains(&replacement.id)));
    for run in [&original, &replacement] {
        assert_eq!(run.model.as_deref(), Some("contract-generic-model"));
        assert!(lingonberry_core::discovery::provider_supports_model(run.provider.as_deref().unwrap(), run.model.as_deref().unwrap(), &retry_discovery));
        persisted(&db, run);
    }
    retry_server.abort();
    let _ = retry_server.await;
    let retry_requests = retry_requests.lock().unwrap();
    assert_eq!(retry_requests.len(), 2, "exactly one retry across compatible APIs");
    assert_ne!(retry_requests[0].0, retry_requests[1].0);
    for (_, request) in retry_requests.iter() { assert_eq!(request["model"], "contract-generic-model"); }
    operations += 2;
    assert_eq!(operations, 26);
    assert_eq!(SqliteStore::open_path(&db).unwrap().list_runs().len(), operations);
}
