use lingonberry_core::{
    config::Config,
    mcp::handle_mcp_request,
    server::{dispatch_run_async, AppState, DispatchOptions},
    storage::SqliteStore,
    types::{Agent, DiscoveryData, RunState},
};
use serde_json::{json, Value};
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command, sync::OnceLock};
use tempfile::{tempdir, TempDir};

fn isolated_home() -> &'static Path {
    static HOME: OnceLock<TempDir> = OnceLock::new();
    HOME.get_or_init(|| {
        let dir = tempdir().unwrap();
        std::env::set_var("LINGONBERRY_HOME", dir.path());
        dir
    }).path()
}

fn stub(dir: &Path, body: &str) -> String {
    let path = dir.join("codex");
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path.to_string_lossy().into_owned()
}

fn state(worker: String) -> AppState {
    isolated_home();
    let mut cfg = Config::default();
    cfg.user_asset_roots.clear();
    cfg.skill_vault_paths.clear();
    let disc = DiscoveryData {
        agents: vec![Agent { id: "codex".into(), path: Some(worker) }],
        keys: Default::default(), providers: Default::default(), library_dirs: vec![],
        ssh_hosts: vec![], git_projects: vec![], browsers: vec![], stores: vec![], keychain_slots: vec![],
    };
    AppState::new(cfg, disc, SqliteStore::open_in_memory().unwrap())
}

fn git(repo: &Path, args: &[&str]) {
    let out = Command::new("git").args(args).current_dir(repo).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

async fn terminal(state: &AppState, id: &str) -> lingonberry_core::types::Run {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let run = state.store.get_run(id).unwrap();
        if !matches!(run.state, RunState::Running | RunState::Leased) { return run; }
        assert!(std::time::Instant::now() < deadline, "run never finished: {run:?}");
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn apply_before_terminal() {
    isolated_home();
    for scenario in ["dirty", "merge_conflict", "clean"] {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q"]);
        git(&repo, &["config", "user.name", "Test"]);
        git(&repo, &["config", "user.email", "test@example.invalid"]);
        fs::write(repo.join("result"), "before\n").unwrap();
        if scenario == "clean" {
            // Hold git's checkout/apply path open so a premature terminal publish
            // is observable by the independent polling runtime thread.
            fs::write(repo.join(".gitattributes"), "result filter=slow\n").unwrap();
            git(&repo, &["config", "filter.slow.smudge", "sleep 0.2; cat"]);
        }
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-qm", "initial"]);
        let state = state(stub(dir.path(), "printf 'after\\n' > result\nprintf 'worker complete\\n'"));
        if scenario == "dirty" { fs::write(repo.join("owner-change"), "keep").unwrap(); }
        let gate = if scenario == "merge_conflict" {
            // Diverge base HEAD after the worker started, conflicting with its edit.
            format!("printf 'competing\\n' > '{0}/result' && git -C '{0}' add result && git -C '{0}' commit -qm competing", repo.display())
        } else { "true".into() };
        let run = dispatch_run_async(state.clone(), DispatchOptions {
            prompt: "update result".into(), worker_id: Some("codex".into()),
            cwd: Some(repo.to_string_lossy().into_owned()), use_worktree: true,
            sandbox_tier: Some("worktree_only".into()), gate_cmd: Some(gate),
            ..Default::default()
        });
        // Poll the same store exposed to HTTP/MCP/CLI observers.
        let final_run = terminal(&state, &run.id).await;
        if scenario != "clean" {
            assert!(matches!(final_run.state, RunState::Failed | RunState::Blocked), "apply failure published as {:?}", final_run.state);
            assert_eq!(final_run.worktree_status.as_deref(), Some("conflict"));
            assert!(final_run.error.as_deref().unwrap().contains(if scenario == "dirty" { "uncommitted" } else { "conflict" }));
            let wt = final_run.worktree_path.as_deref().unwrap();
            assert_eq!(fs::read_to_string(Path::new(wt).join("result")).unwrap(), "after\n");
            if scenario == "dirty" {
                assert_eq!(fs::read_to_string(repo.join("owner-change")).unwrap(), "keep");
                let out = cli(dir.path(), "run", &["--worktree", "--gate", "true", "--cwd", repo.to_str().unwrap()]);
                assert!(!out.status.success(), "CLI accepted apply conflict");
                assert!(String::from_utf8_lossy(&out.stderr).contains("Worktree apply failed"));
            } else {
                assert_eq!(fs::read_to_string(repo.join("result")).unwrap(), "competing\n");
            }
        } else {
            assert_eq!(final_run.state, RunState::Done);
            assert_eq!(final_run.worktree_status.as_deref(), Some("applied"));
            assert_eq!(fs::read_to_string(repo.join("result")).unwrap(), "after\n");
        }
    }
}

async fn mcp(state: &AppState, name: &str, args: Value) -> Value {
    let response = handle_mcp_request(&json!({"jsonrpc":"2.0", "id":1, "method":"tools/call",
        "params":{"name":name,"arguments":args}}), state).await;
    serde_json::from_str(response["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
}

fn cli(dir: &Path, subcommand: &str, extra: &[&str]) -> std::process::Output {
    let home = dir.join("home");
    fs::create_dir_all(&home).unwrap();
    let mut cfg = Config::default();
    cfg.user_asset_roots.clear();
    cfg.skill_vault_paths.clear();
    fs::write(home.join("config.json"), serde_json::to_vec(&cfg).unwrap()).unwrap();
    Command::new(env!("CARGO_BIN_EXE_lingonberry-core"))
        .env_clear().env("HOME", &home).env("LINGONBERRY_HOME", &home)
        .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .current_dir(dir).args([subcommand, "simple task", "--worker", "codex"])
        .args(extra).output().unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn truthful_outcomes() {
    let dir = tempdir().unwrap();
    stub(dir.path(), "printf 'worker complete\\n'");
    let mut defects = vec![];
    for subcommand in ["run", "fanout"] {
        for (extra, success) in [
            (vec![], false), (vec!["--gate", "false"], false),
            (vec!["--gate", "true"], true), (vec!["--accept-unverified"], true),
            (vec!["--accept-unverified", "--gate", "false"], false),
        ] {
            let out = cli(dir.path(), subcommand, &extra);
            if out.status.success() != success {
                defects.push(format!("{subcommand} {extra:?}: exit {:?}, stderr={}", out.status.code(), String::from_utf8_lossy(&out.stderr)));
            }
        }
    }
    // One bad member must fail the whole fanout even when another member passes.
    let worker = stub(dir.path(), "case \"$*\" in *fail-member*) exit 7;; esac\nprintf 'worker complete\\n'");
    let out = cli(dir.path(), "fanout", &["fail-member", "--gate", "true", "--accept-unverified"]);
    assert!(!out.status.success(), "CLI accepted a failed fanout member");
    let runs: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(runs.as_array().unwrap().iter().any(|r| r["state"] == "done"));
    assert!(runs.as_array().unwrap().iter().any(|r| r["state"] == "failed"));
    let state = state(worker);
    for name in ["lb_run", "lb_fanout"] {
        for (gate, ok) in [("none", false), ("false", false), ("true", true)] {
            let result = mcp(&state, name, json!({"prompt":"simple task", "prompts":["one", "two"],
                "worker":"codex", "cwd":dir.path(), "gate":gate, "wait_ms":5000})).await;
            if result["ok"] != ok { defects.push(format!("{name} gate={gate}: ok={}", result["ok"])); }
        }
    }
    let result = mcp(&state, "lb_fanout", json!({"prompts":["one", "fail-member"],
        "worker":"codex", "cwd":dir.path(), "gate":"true", "wait_ms":5000})).await;
    assert_eq!(result["ok"], false);
    assert_eq!(result["failed_count"], 1);
    // A pending request is accepted, with no fabricated failure after wait_ms.
    let slow = tempdir().unwrap();
    let slow_state = self::state(stub(slow.path(), "sleep 0.3\nprintf 'worker complete\\n'"));
    for name in ["lb_run", "lb_fanout"] {
        let result = mcp(&slow_state, name, json!({"prompt":"simple task", "prompts":["one", "two"],
            "worker":"codex", "cwd":slow.path(), "gate":"true", "wait_ms":0})).await;
        if result["ok"] != true || result["status"] != "running" || !result["error"].is_null() {
            defects.push(format!("{name} pending: ok={}, status={}, error={}", result["ok"], result["status"], result["error"]));
        }
        if name == "lb_run" { terminal(&slow_state, result["run"]["id"].as_str().unwrap()).await; }
        else { for run in result["runs"].as_array().unwrap() { terminal(&slow_state, run["id"].as_str().unwrap()).await; } }
    }
    assert!(defects.is_empty(), "{}", defects.join("\n"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn silent_worker_progress() {
    isolated_home();
    let dir = tempdir().unwrap();
    let repo = dir.path().join("repo");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "user.email", "test@example.invalid"]);
    fs::write(repo.join("result"), "before").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "initial"]);
    let state = state(stub(dir.path(), "sleep 0.4\nprintf 'partial output '\nsleep 0.4\nprintf after > result\nsleep 2\nprintf after > result\nsleep 1"));
    let run = dispatch_run_async(state.clone(), DispatchOptions {
        prompt: "update result".into(), worker_id: Some("codex".into()),
        cwd: Some(repo.to_string_lossy().into_owned()), use_worktree: true,
        sandbox_tier: Some("worktree_only".into()), gate_cmd: Some("true".into()),
        ..Default::default()
    });
    let start = std::time::Instant::now();
    let mut partial_seen = false;
    let mut delta_seen = false;
    let mut stable = None;
    while start.elapsed().as_secs_f32() < 3.5 {
        let current = state.store.get_run(&run.id).unwrap();
        if let Some(path) = current.log_path.as_deref() {
            let log = fs::read_to_string(path).unwrap_or_default();
            partial_seen |= log.contains("partial output") && current.state == RunState::Running;
            if log.contains("[worktree]") && current.state == RunState::Running {
                delta_seen = true;
                if start.elapsed().as_secs_f32() > 1.8 && stable.is_none() {
                    stable = current.last_activity_at.clone();
                }
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    }
    let before_exit = state.store.get_run(&run.id).unwrap();
    let final_run = terminal(&state, &run.id).await;
    assert!(partial_seen, "unterminated output was buffered until exit");
    assert!(delta_seen, "silent worktree delta was not logged before exit");
    assert_eq!(stable, before_exit.last_activity_at, "unchanged content advanced activity");
    let log = fs::read_to_string(final_run.log_path.unwrap()).unwrap();
    assert_eq!(log.matches("[worktree]").count(), 1, "same content counted twice");
    assert_eq!(final_run.state, RunState::Done);
    let activity = final_run.last_activity_at;
    state.store.touch_run_activity(&run.id);
    let after_touch = state.store.get_run(&run.id).unwrap();
    assert_eq!(after_touch.state, RunState::Done);
    assert_eq!(after_touch.last_activity_at, activity, "late output changed a terminal run");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deadline_vs_stall() {
    use lingonberry_core::hermes::detect_stalls_and_loops;
    let dir = tempdir().unwrap();
    let state = state(stub(dir.path(), "sleep 6"));
    let result = mcp(&state, "lb_run", json!({"prompt":"simple task", "worker":"codex",
        "cwd":dir.path(), "gate":"true", "wait_ms":0, "execution_timeout_s":5})).await;
    let id = result["run"]["id"].as_str().unwrap();
    let original = state.store.get_run(id).unwrap();
    let mut data = serde_json::to_value(&original).unwrap();
    data["execution_timeout_s"] = json!(600);
    data["created_at"] = json!((chrono::Utc::now() - chrono::Duration::seconds(121)).to_rfc3339());
    data["last_activity_at"] = Value::Null;
    let simulated = serde_json::from_value(data.clone()).unwrap();
    let simulated_store = SqliteStore::open_in_memory().unwrap();
    simulated_store.insert_run(&simulated).unwrap();
    let cfg = state.config.lock().unwrap().clone();
    assert_eq!(detect_stalls_and_loops(&simulated_store, &state.registry, &cfg), 0,
        "nominal stall timer killed a silent one-shot");
    data["created_at"] = json!((chrono::Utc::now() - chrono::Duration::seconds(601)).to_rfc3339());
    data["last_activity_at"] = json!(chrono::Utc::now().to_rfc3339());
    simulated_store.insert_run(&serde_json::from_value(data).unwrap()).unwrap();
    let expired = detect_stalls_and_loops(&simulated_store, &state.registry, &cfg);
    let class = simulated_store.get_run(id).unwrap().failure_class;
    assert_eq!(simulated_store.get_run(id).unwrap().stall_count, 0);
    let mut dead = serde_json::to_value(&original).unwrap();
    dead["os_pid"] = json!(u32::MAX);
    simulated_store.insert_run(&serde_json::from_value(dead).unwrap()).unwrap();
    assert_eq!(detect_stalls_and_loops(&simulated_store, &state.registry, &cfg), 1);
    assert_eq!(simulated_store.get_run(id).unwrap().failure_class.as_deref(), Some("stall_dead_pid"));
    // The independent live stub must obey the same short deadline.
    let final_run = terminal(&state, id).await;
    assert_eq!(expired, 1, "progress extended the hard deadline");
    assert_eq!(class.as_deref(), Some("execution_timeout"));
    assert_eq!(final_run.failure_class.as_deref(), Some("execution_timeout"));
    assert!(final_run.elapsed_ms.unwrap() < 6000);
    // Bound a caller's budget, rather than allowing an unbounded implementation run.
    let result = mcp(&state, "lb_run", json!({"prompt":"simple task", "worker":"codex",
        "cwd":dir.path(), "wait_ms":0, "execution_timeout_s":u64::MAX})).await;
    assert_eq!(result["run"]["execution_timeout_s"], 3600);
    // Cancel via the in-process owner; never leave the stub running after this test.
    let pid = result["run"]["pid"].as_u64().unwrap() as u32;
    if let Some(tx) = state.active_cancels.lock().unwrap().remove(&pid) { let _ = tx.send(()); }
    terminal(&state, result["run"]["id"].as_str().unwrap()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn async_submission() {
    use lingonberry_core::server::build_router;
    isolated_home();
    let dir = tempdir().unwrap();
    let home = dir.path().join("home");
    fs::create_dir(&home).unwrap();
    let mut state = state(stub(dir.path(), "sleep 1.5\nprintf 'survived client exit\\n'"));
    state.store = SqliteStore::open_path(&home.join("router.db")).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    assert_ne!(port, 8799);
    state.config.lock().unwrap().port = port;
    fs::write(home.join("config.json"), serde_json::to_vec(&*state.config.lock().unwrap()).unwrap()).unwrap();
    // Test-only token, never a live token/key.
    fs::write(home.join("api.token"), &state.api_token).unwrap();
    let app = build_router(state.clone());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap(); });
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lingonberry-core"));
    cmd.env_clear().env("HOME", &home).env("LINGONBERRY_HOME", &home)
        .env("PATH", "/usr/bin:/bin").current_dir(dir.path());
    let start = std::time::Instant::now();
    let out = cmd.args(["run", "simple task", "--worker", "codex", "--submit",
        "--execution-timeout-s", "20", "--gate", "true", "--cwd", dir.path().to_str().unwrap()]).output().unwrap();
    let elapsed = start.elapsed();
    if !out.status.success() {
        server.abort();
        panic!("submit failed: {}", String::from_utf8_lossy(&out.stderr));
    }
    let id = String::from_utf8(out.stdout).unwrap().trim().to_string();
    let final_run = terminal(&state, &id).await;
    let inspected = Command::new(env!("CARGO_BIN_EXE_lingonberry-core"))
        .env_clear().env("HOME", &home).env("LINGONBERRY_HOME", &home)
        .env("PATH", "/usr/bin:/bin").args(["inspect", &id]).output().unwrap();
    server.abort();
    let _ = server.await;
    let count = state.store.list_runs().len();
    let refused = Command::new(env!("CARGO_BIN_EXE_lingonberry-core"))
        .env_clear().env("HOME", &home).env("LINGONBERRY_HOME", &home)
        .env("PATH", "/usr/bin:/bin").args(["run", "simple task", "--submit"]).output().unwrap();
    assert!(!refused.status.success(), "submit silently fell back to local execution");
    assert_eq!(state.store.list_runs().len(), count);
    assert!(inspected.status.success());
    let polled: Value = serde_json::from_slice(&inspected.stdout).unwrap();
    assert_eq!(polled["run"]["state"], "done");
    assert!(elapsed.as_secs_f32() < 1.0, "submit blocked for {elapsed:?}");
    assert_eq!(final_run.state, RunState::Done);
    assert_eq!(final_run.output.as_deref().unwrap().trim(), "survived client exit");
    assert_eq!(serde_json::to_value(final_run).unwrap()["execution_timeout_s"], 20);
}
