use std::process::Command;

fn plan(manifest: bool, extra: &[&str]) -> serde_json::Value {
    let home = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    if manifest {
        std::fs::write(repo.path().join("Cargo.toml"), "[package]").unwrap();
    }
    let out = Command::new(env!("CARGO_BIN_EXE_lingonberry-core"))
        .env("LINGONBERRY_HOME", home.path())
        .args(["do", "fix the flaky test", "--dry-run", "--cwd"])
        .arg(repo.path())
        .args(extra)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn do_without_cwd_gates_the_current_directory() {
    let home = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    std::fs::write(repo.path().join("Cargo.toml"), "[package]").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lingonberry-core"))
        .env("LINGONBERRY_HOME", home.path())
        .current_dir(repo.path())
        .args(["do", "fix it", "--dry-run"])
        .output()
        .unwrap();
    let plan: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(plan["gate"], "test");
}

#[test]
fn do_fills_worker_worktree_and_gate() {
    let p = plan(true, &[]);
    assert_eq!(p["worker"], "pi:nim");
    assert_eq!(p["worktree"], true);
    assert_eq!(p["gate"], "test");
    assert!(p["prompt"].as_str().unwrap().starts_with("fix the flaky test"));
}

#[test]
fn do_read_only_needs_no_worktree_or_gate_and_flags_override() {
    let p = plan(true, &["--read-only"]);
    assert_eq!(p["worktree"], false);
    assert!(p["gate"].is_null());
    assert!(plan(false, &[])["gate"].is_null());
    assert_eq!(plan(false, &["--gate", "true", "--worker", "codex"])["gate"], "true");
}
