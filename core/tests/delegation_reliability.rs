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
    for scenario in ["dirty", "dirty_disjoint", "merge_conflict", "clean"] {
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
        if scenario == "dirty" {
            // The owner is mid-edit on the very file the worker changes: must not clobber, must save a patch.
            fs::write(repo.join("result"), "owner edit\n").unwrap();
        }
        if scenario == "dirty_disjoint" { fs::write(repo.join("owner-change"), "keep").unwrap(); }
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
        if scenario == "dirty_disjoint" {
            // Real work is dirty by default: disjoint edits must apply and the owner file must survive.
            assert_eq!(final_run.state, RunState::Done, "{:?}", final_run.error);
            assert_eq!(final_run.worktree_status.as_deref(), Some("applied"));
            assert_eq!(fs::read_to_string(repo.join("result")).unwrap(), "after\n");
            assert_eq!(fs::read_to_string(repo.join("owner-change")).unwrap(), "keep");
        } else if scenario != "clean" {
            assert!(matches!(final_run.state, RunState::Failed | RunState::Blocked), "apply failure published as {:?}", final_run.state);
            assert_eq!(final_run.worktree_status.as_deref(), Some("conflict"), "{:?}", final_run.error);
            assert!(final_run.error.as_deref().unwrap().contains(if scenario == "dirty" { "overlap" } else { "conflict" }));
            let wt = final_run.worktree_path.as_deref().unwrap();
            assert_eq!(fs::read_to_string(Path::new(wt).join("result")).unwrap(), "after\n");
            if scenario == "dirty" {
                assert_eq!(fs::read_to_string(repo.join("result")).unwrap(), "owner edit\n");
                assert!(final_run.error.as_deref().unwrap().contains(".patch"));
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
    fs::write(repo.join(".gitignore"), "*.tmp\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "initial"]);
    let state = state(stub(dir.path(), "sleep 0.4\nprintf 'partial output '\nsleep 0.4\nprintf after > r.tmp && mv r.tmp result\nsleep 2\nprintf after > r.tmp && mv r.tmp result\nsleep 1"));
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
    assert!(partial_seen, "unterminated output was buffered until exit: {final_run:?}");
    assert!(delta_seen, "silent worktree delta was not logged before exit");
    assert_eq!(stable, before_exit.last_activity_at, "unchanged content advanced activity");
    let log = fs::read_to_string(final_run.log_path.unwrap()).unwrap();
    assert_eq!(log.matches("[worktree]").count(), 1, "same content counted twice:\n{log}");
    assert!(log.contains("file content delta: modified result"), "delta did not name the file:\n{log}");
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
    let out = cmd.args(["run", "simple task", "--worker", "codex", "--submit",
        "--execution-timeout-s", "20", "--gate", "true", "--cwd", dir.path().to_str().unwrap()]).output().unwrap();
    if !out.status.success() {
        server.abort();
        panic!("submit failed: {}", String::from_utf8_lossy(&out.stderr));
    }
    let id = String::from_utf8(out.stdout).unwrap().trim().to_string();
    // Verify submit returned before worker finished: run must be non-terminal.
    let immediate = state.store.get_run(&id).unwrap();
    assert!(matches!(immediate.state, RunState::Queued | RunState::Leased | RunState::Running),
        "submit did not return early: state={:?}", immediate.state);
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
    assert_eq!(final_run.state, RunState::Done);
    assert_eq!(final_run.output.as_deref().unwrap().trim(), "survived client exit");
    assert_eq!(serde_json::to_value(final_run).unwrap()["execution_timeout_s"], 20);
}


// These CLI tests keep environment changes in child processes: no real HOME,
// provider keys, default port, or global pi configuration is used.
fn reliability_cli(dir: &Path, router_home: &Path, subcommand: &str, pi: bool) -> Command {
    let home = dir.join("owner-home");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(router_home).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    assert_ne!(port, 8799);
    let mut cfg = Config::default();
    cfg.port = port;
    cfg.cli_timeout_s = 1;
    cfg.user_asset_roots.clear();
    cfg.skill_vault_paths.clear();
    fs::write(router_home.join("config.json"), serde_json::to_vec(&cfg).unwrap()).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lingonberry-core"));
    cmd.env_clear().env("HOME", home).env("LINGONBERRY_HOME", router_home)
        .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
        .env("GIT_CONFIG_NOSYSTEM", "1").current_dir(dir)
        .args([subcommand, "write result", "--worker", if pi { "pi:nim" } else { "codex" },
            "--gate", "true"]);
    if pi { cmd.env("NIM_1", "test-only-not-a-real-key"); }
    cmd
}

fn pi_stub(dir: &Path) {
    let path = dir.join("pi");
    fs::write(&path, "#!/bin/sh\nprintf 'stub was called\\n' > pi-called\nprintf '<write_file>narrated</write_file>\\n'\n").unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn pi_without_daemon() {
    for subcommand in ["run", "fanout"] {
        let dir = tempdir().unwrap();
        pi_stub(dir.path());
        let router = dir.path().join("router");
        let mut cmd = reliability_cli(dir.path(), &router, subcommand, true);
        // Prevent even the buggy API fallback from contacting a real provider.
        fs::write(router.join("keychain-slots.json"), serde_json::to_vec(&json!([{
            "slot":"NIM_1", "provider":"nim", "label":"test", "cost_tier":"free_tier",
            "rpm_limit":null, "base_url":"http://127.0.0.1:0/v1", "model":null
        }])).unwrap()).unwrap();
        let out = cmd.output().unwrap();
        assert!(!out.status.success(), "{subcommand} silently accepted a tool-free write");
        let store = SqliteStore::open_path(&router.join("router.db")).unwrap();
        let runs = store.list_runs();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].state, RunState::Blocked, "{subcommand}: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(runs[0].failure_class.as_deref(), Some("proxy_unavailable"));
        assert!(runs[0].error.as_deref().unwrap().contains("proxy_unavailable"));
        assert!(!dir.path().join("pi-called").exists());
    }
}

#[test]
fn isolated_home_pi_config() {
    if std::env::var_os("LB_PI_CONFIG_CHILD").is_some() {
        let disc = DiscoveryData {
            agents: vec![], keys: [("nim".into(), vec!["NIM_1".into()])].into(),
            providers: Default::default(), library_dirs: vec![], ssh_hosts: vec![],
            git_projects: vec![], browsers: vec![], stores: vec![], keychain_slots: vec![],
        };
        lingonberry_core::discovery::configure_pi_rust(Path::new(&std::env::var_os("HOME").unwrap()), &disc).unwrap();
        return;
    }
    let dir = tempdir().unwrap();
    pi_stub(dir.path());
    let home = dir.path().join("owner-home");
    let global = home.join(".pi/agent");
    fs::create_dir_all(&global).unwrap();
    for file in ["auth.json", "models.json"] { fs::write(global.join(file), "owner sentinel").unwrap(); }
    let mut first = None;
    for router in [dir.path().join("router-one"), dir.path().join("router-two"), home.join(".lingonberry")] {
        let _ = reliability_cli(dir.path(), &router, "run", true);
        let out = Command::new(std::env::current_exe().unwrap())
            .env_clear().env("HOME", &home).env("LINGONBERRY_HOME", &router)
            .env("LB_PI_CONFIG_CHILD", "1").env("PATH", "/usr/bin:/bin")
            .args(["--exact", "isolated_home_pi_config", "--nocapture"]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        for file in ["auth.json", "models.json"] {
            assert!(fs::read_to_string(global.join(file)).unwrap() == "owner sentinel", "global pi config was rewritten");
        }
        let models = fs::read_to_string(router.join("pi/agent/models.json")).unwrap();
        let cfg: Config = serde_json::from_slice(&fs::read(router.join("config.json")).unwrap()).unwrap();
        assert!(models.contains(&format!("127.0.0.1:{}/v1", cfg.port)));
        let token = fs::read_to_string(router.join("proxy.token")).unwrap();
        assert!(models.contains(token.trim()));
        let auth = router.join("pi/agent/auth.json");
        assert_eq!(fs::metadata(&auth).unwrap().permissions().mode() & 0o777, 0o600);
        if let Some((path, bytes)) = first.take() {
            assert_eq!(fs::read(path).unwrap(), bytes, "second router changed the first");
        } else { first = Some((auth.clone(), fs::read(auth).unwrap())); }
    }
}

#[test]
fn apply_never_hangs() {
    for (subcommand, stage) in [("run", "snapshot"), ("fanout", "snapshot"), ("run", "apply"), ("fanout", "apply"), ("fanout", "cleanup")] {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q"]);
        git(&repo, &["config", "user.name", "Test"]);
        git(&repo, &["config", "user.email", "test@example.invalid"]);
        fs::write(repo.join("result"), "before\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-qm", "initial"]);
        // Hang either the snapshot hook or git apply itself, after the gate passed.
        let sleeper = if stage == "snapshot" { repo.join(".git/hooks/pre-commit") } else { dir.path().join("git") };
        let pid_file = dir.path().join("apply-pid");
        let body = format!("printf '%s' $$ > '{}'\nexec sleep 30\n", pid_file.display());
        let script = if stage == "snapshot" { format!("#!/bin/sh\n{body}") }
            else {
                let predicate = if stage == "apply" { "[ \"$1\" = apply ]" }
                    else { "[ \"$1\" = worktree ] && [ \"$2\" = remove ]" };
                format!("#!/bin/sh\nif {predicate}; then\n{body}fi\nexec /usr/bin/git \"$@\"\n")
            };
        fs::write(&sleeper, script).unwrap();
        fs::set_permissions(sleeper, fs::Permissions::from_mode(0o755)).unwrap();
        stub(dir.path(), "printf 'after\\n' > result\nprintf 'complete\\n'");
        let router = dir.path().join("router");
        let start = std::time::Instant::now();
        let mut cmd = reliability_cli(dir.path(), &router, subcommand, false);
        // 1s expired on slow macOS runners before Git ever reached the hanging hook.
        let config = router.join("config.json");
        let mut cfg: Config = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
        cfg.cli_timeout_s = 5;
        fs::write(&config, serde_json::to_vec(&cfg).unwrap()).unwrap();
        let out = cmd.args(["--worktree", "--cwd", repo.to_str().unwrap()]).output().unwrap();
        if stage == "snapshot" {
            // Snapshot commits run with hooks disabled, so a hanging repo hook can no longer stall
            // the apply: the run must succeed quickly and the hook must never have started.
            assert!(out.status.success(), "{subcommand}/snapshot failed: {}", String::from_utf8_lossy(&out.stderr));
            assert!(start.elapsed().as_secs_f32() < 25.0, "{subcommand}/snapshot was slow ({:?})", start.elapsed());
            assert!(!pid_file.exists(), "{subcommand}/snapshot ran the repo pre-commit hook");
            assert_eq!(fs::read_to_string(repo.join("result")).unwrap(), "after\n");
            continue;
        }
        assert!(!out.status.success(), "{subcommand} accepted hanging apply");
        // The hook sleeps 30s, so anything under 25s proves the deadline fired.
        assert!(start.elapsed().as_secs_f32() < 25.0, "{subcommand}/{stage}: apply deadline was not enforced ({:?})", start.elapsed());
        let pid = fs::read_to_string(pid_file).unwrap_or_else(|e| panic!(
            "{subcommand}/{stage} hook never ran: {e}; stderr={}", String::from_utf8_lossy(&out.stderr)));
        assert!(!Command::new("/bin/kill").args(["-0", pid.trim()]).output().unwrap().status.success(),
            "timed-out Git subprocess was left running");
        let store = SqliteStore::open_path(&router.join("router.db")).unwrap();
        let runs = store.list_runs();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].state, RunState::Failed);
        assert_eq!(runs[0].failure_class.as_deref(), Some("apply_failed"), "{subcommand}/{stage}: {:?}", runs[0].error);
        assert!(runs[0].error.as_deref().unwrap().contains("deadline"));
        assert!(Path::new(runs[0].worktree_path.as_deref().unwrap()).join("result").exists());
        assert_eq!(fs::read_to_string(repo.join("result")).unwrap(), if stage == "cleanup" { "after\n" } else { "before\n" });
        // Force a Rust panic at the apply boundary without a production fault hook.
        // Instant + Duration::MAX overflows; this must become an error, not escape.
        let handle = lingonberry_core::harness::WorktreeHandle {
            repo_root: repo.clone(), worktree_path: runs[0].worktree_path.as_deref().unwrap().into(),
        };
        let error = handle.apply_to_base_bounded(std::time::Duration::MAX).unwrap_err();
        assert!(error.contains("panicked"));
        assert!(handle.worktree_path.join("result").exists());
    }
}


#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn packet_boundary() {
    use axum::{routing::post, Router};
    use std::sync::{Arc, Mutex};
    isolated_home();
    // Synthetic credential, scoped to this test's local HTTP endpoint. Never resolve an owner slot.
    std::env::set_var("PACKET_BOUNDARY_TEST_KEY", "packet-fixture-not-a-secret");
    for outcome in ["ok", "tools", "length", "quota", "redirect"] {
        let dir = tempdir().unwrap();
        let attachment = dir.path().join("approved.txt");
        fs::write(&attachment, "APPROVED_SUBJECT_V1").unwrap();
        let attachment = attachment.canonicalize().unwrap();
        fs::create_dir_all(dir.path().join(".kiro/steering")).unwrap();
        fs::write(dir.path().join(".kiro/steering/packet.md"), "packet boundary review PRIVATE_STEERING_CANARY").unwrap();
        let marker = dir.path().join("worker-started");
        let binary = stub(dir.path(), "touch worker-started; printf PRIVATE_CLI_CONTEXT");
        let requests = Arc::new(Mutex::new(Vec::<Value>::new()));
        let capture = requests.clone();
        let app = Router::new().route("/v1/chat/completions", post(move |axum::Json(body): axum::Json<Value>| {
            let capture = capture.clone();
            async move {
                capture.lock().unwrap().push(body);
                let (status, body) = match outcome {
                    "redirect" => (307, json!({"error":"fixture redirect"})),
                    "quota" => (429, json!({"error":"fixture quota pause"})),
                    "length" => (200, json!({"choices":[{"message":{"content":""},"finish_reason":"length"}]})),
                    "tools" => (200, json!({"choices":[{"message":{"content":null,"tool_calls":[{"id":"probe","type":"function","function":{"name":"read","arguments":"{\"path\":\"private-canary\"}"}}]},"finish_reason":"tool_calls"}]})),
                    _ => (200, json!({"choices":[{"message":{"content":"APPROVED_SUBJECT_V1 reviewed"},"finish_reason":"stop"}]})),
                };
                use axum::response::IntoResponse;
                let mut response = (axum::http::StatusCode::from_u16(status).unwrap(), axum::Json(body)).into_response();
                response.headers_mut().insert(axum::http::header::LOCATION,
                    axum::http::HeaderValue::from_static("/v1/chat/completions"));
                response
            }
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let mut cfg = Config::default();
        cfg.port = port; // A listener exists: ordinary dispatch would choose the filesystem-capable pi CLI.
        cfg.user_asset_roots.clear();
        cfg.skill_vault_paths.clear();
        let mut disc = state(binary.clone()).discovery.lock().unwrap().clone();
        disc.agents = vec![Agent { id: "pi".into(), path: Some(binary) }];
        disc.keys.insert("nim".into(), vec!["PACKET_BOUNDARY_TEST_KEY".into()]);
        disc.providers.insert("nim".into(), lingonberry_core::types::Provider {
            id: "nim".into(), base_url: format!("http://127.0.0.1:{port}/v1"), style: None,
        });
        let store = SqliteStore::open_in_memory().unwrap();
        store.index_run_fts("old-private", "packet boundary review", "gather", "general_synthesis", "pi:nim", "", "PRIVATE_RECALL_CANARY").unwrap();
        let state = AppState::new(cfg, disc, store);
        let run = dispatch_run_async(state.clone(), DispatchOptions {
            prompt: "packet boundary review".into(), worker_id: Some("pi:nim".into()),
            model_override: Some("nvidia/nemotron-3.5-super-vl-120b-a12b".into()),
            read_only: true, reference_files: vec![attachment.clone()],
            cwd: Some(dir.path().to_string_lossy().into_owned()),
            execution_timeout_s: Some(5), allow_keys: true, ..Default::default()
        });
        let run = terminal(&state, &run.id).await;
        server.abort();
        let _ = server.await;
        assert_eq!(requests.lock().unwrap().len(), 1, "{outcome}: expected exactly one packet API request, got {:?}", run.error);
        assert!(!marker.exists(), "{outcome}: packet must never spawn a CLI");
        assert!(run.os_pid.is_none());
        assert!(run.recall_hits.is_empty());
        assert_eq!(run.sandbox_tier.as_deref(), Some("data_only_api"));
        assert!(run.steps.iter().any(|s| s.stage == "packet" && s.detail.contains("input_sha256=")));
        let body = requests.lock().unwrap()[0].clone();
        assert_eq!(body["messages"].as_array().unwrap().len(), 1);
        let sent = body["messages"][0]["content"].as_str().unwrap();
        assert!(sent.starts_with("packet boundary review\nReference files below"));
        assert!(sent.contains("APPROVED_SUBJECT_V1"));
        assert!(sent.contains("sha256"));
        assert!(!sent.contains("PRIVATE_RECALL_CANARY"));
        assert!(!sent.contains("PRIVATE_CLI_CONTEXT"));
        assert!(!sent.contains("PRIVATE_STEERING_CANARY"));
        assert!(!run.steps.iter().any(|s| matches!(s.stage.as_str(), "pre_hook" | "post_hook" | "steering")));
        assert!(!sent.contains("Context Roots"));
        assert!(body.get("tools").is_none());
        assert!(body.get("functions").is_none());
        if outcome == "ok" {
            assert_eq!(run.state, RunState::Unverified, "packet prose alone is not verified completion");
            assert!(run.output.unwrap().contains("APPROVED_SUBJECT_V1"));
        } else {
            assert!(!matches!(run.state, RunState::Done | RunState::Unverified));
        }
    }
}

#[tokio::test]
async fn packet_rejects_cli_and_symlink() {
    isolated_home();
    let dir = tempdir().unwrap();
    let file = dir.path().join("approved.txt");
    fs::write(&file, "approved").unwrap();
    let file = file.canonicalize().unwrap();
    let state = state(stub(dir.path(), "touch worker-started"));
    let options = DispatchOptions {
        prompt: "review packet".into(), worker_id: Some("codex".into()),
        model_override: Some("fixture-model".into()), read_only: true,
        reference_files: vec![file.clone()], ..Default::default()
    };
    let blocked = dispatch_run_async(state.clone(), options.clone());
    assert_eq!(blocked.state, RunState::Blocked);
    assert_eq!(blocked.failure_class.as_deref(), Some("packet_worker_unsupported"));
    assert!(!dir.path().join("worker-started").exists());
    let link = dir.path().join("escape.txt");
    std::os::unix::fs::symlink(&file, &link).unwrap();
    let rejected = dispatch_run_async(state.clone(), DispatchOptions { reference_files: vec![link], ..options.clone() });
    assert_eq!(rejected.state, RunState::Blocked);
    assert!(rejected.error.unwrap().contains("symlink"));
    let alias = dir.path().join("parent-escape");
    std::os::unix::fs::symlink(file.parent().unwrap(), &alias).unwrap();
    let escaped = dispatch_run_async(state.clone(), DispatchOptions {
        reference_files: vec![alias.join("approved.txt")], ..options.clone()
    });
    assert_eq!(escaped.state, RunState::Blocked);
    assert!(escaped.error.unwrap().contains("symlink"));
    for (worker, model, gate) in [(None, options.model_override.clone(), None),
        (options.worker_id.clone(), None, None),
        (options.worker_id.clone(), options.model_override.clone(), Some("true".into()))] {
        let blocked = dispatch_run_async(state.clone(), DispatchOptions {
            worker_id: worker, model_override: model, gate_cmd: gate, ..options.clone()
        });
        assert_eq!(blocked.failure_class.as_deref(), Some("packet_contract_required"));
    }
    let cli_result = cli(dir.path(), "run", &["--read-only", "--model", "fixture-model", "--reference-file", file.to_str().unwrap()]);
    assert!(!cli_result.status.success());
    assert!(String::from_utf8_lossy(&cli_result.stderr).contains("reference packets require a provider API worker"));
}

fn repo_with_two_files(dir: &Path) -> std::path::PathBuf {
    let repo = dir.join("repo");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "user.email", "test@example.invalid"]);
    fs::write(repo.join("keep.txt"), "keep\n").unwrap();
    fs::write(repo.join("gone.txt"), "gone\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "initial"]);
    repo
}

#[test]
fn worker_diff_that_deletes_a_tracked_file_needs_approval() {
    let dir = tempdir().unwrap();
    let repo = repo_with_two_files(dir.path());
    stub(dir.path(), "rm gone.txt\nprintf 'complete\\n'");
    let router = dir.path().join("router");
    let mut cmd = reliability_cli(dir.path(), &router, "run", false);
    let config = router.join("config.json");
    let mut cfg: Config = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
    cfg.cli_timeout_s = 10; // 1s expires on a loaded macOS runner before git finishes
    fs::write(&config, serde_json::to_vec(&cfg).unwrap()).unwrap();
    cmd.args(["--worktree", "--cwd", repo.to_str().unwrap()]).output().unwrap();
    let store = SqliteStore::open_path(&router.join("router.db")).unwrap();
    let runs = store.list_runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].failure_class.as_deref(), Some("needs_approval"), "{:?}", runs[0].error);
    assert_eq!(runs[0].worktree_status.as_deref(), Some("needs_approval"));
    assert!(runs[0].error.as_deref().unwrap().contains("gone.txt"));
    assert!(repo.join("gone.txt").exists(), "the base repo must be untouched");
    assert!(Path::new(runs[0].worktree_path.as_deref().unwrap()).join("keep.txt").exists(), "worktree kept");
}

#[test]
fn approve_flag_lets_a_deleting_diff_apply() {
    let dir = tempdir().unwrap();
    let repo = repo_with_two_files(dir.path());
    stub(dir.path(), "rm gone.txt\nprintf 'complete\\n'");
    let router = dir.path().join("router");
    let mut cmd = reliability_cli(dir.path(), &router, "run", false);
    let config = router.join("config.json");
    let mut cfg: Config = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
    cfg.cli_timeout_s = 10; // 1s expires on a loaded macOS runner before git finishes
    fs::write(&config, serde_json::to_vec(&cfg).unwrap()).unwrap();
    cmd.args(["--worktree", "--approve", "--cwd", repo.to_str().unwrap()]).output().unwrap();
    assert!(!repo.join("gone.txt").exists(), "approved diff should have been applied");
}

#[test]
fn worker_stderr_exec_block_with_git_push_needs_approval() {
    let dir = tempdir().unwrap();
    let repo = repo_with_two_files(dir.path());
    stub(
        dir.path(),
        "printf 'changed\\n' > keep.txt\nprintf 'exec\\n' >&2\nprintf \"/bin/zsh -lc 'git -C repo push origin main' in /tmp/wt\\n\" >&2\nprintf 'complete\\n'",
    );
    let router = dir.path().join("router");
    let mut cmd = reliability_cli(dir.path(), &router, "run", false);
    let config = router.join("config.json");
    let mut cfg: Config = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
    cfg.cli_timeout_s = 10;
    fs::write(&config, serde_json::to_vec(&cfg).unwrap()).unwrap();
    cmd.args(["--worktree", "--cwd", repo.to_str().unwrap()]).output().unwrap();
    let store = SqliteStore::open_path(&router.join("router.db")).unwrap();
    let runs = store.list_runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].failure_class.as_deref(), Some("needs_approval"), "{:?}", runs[0].error);
    assert!(runs[0].error.as_deref().unwrap().contains("git push"), "{:?}", runs[0].error);
    assert_eq!(fs::read_to_string(repo.join("keep.txt")).unwrap(), "keep\n", "base repo untouched");
}
