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
