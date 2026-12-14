#![cfg(unix)]

use std::{fs, path::Path, process::Command};
use std::os::unix::fs::PermissionsExt;

fn fixture(home: &Path) {
    fs::create_dir_all(home.join(".lingonberry")).unwrap();
    fs::create_dir_all(home.join("bin")).unwrap();
    fs::write(home.join(".lingonberry/store-paths.json"), r#"["settings.json"]"#).unwrap();
    fs::write(home.join("settings.json"), r#"{"nvidia":{"key":"sk-fake-old-private"},"google":{"key":"fake-untouched"},"unrelated":42}"#).unwrap();
    let mut cfg = lingonberry_core::config::Config::default();
    cfg.port = 1; // Never contact an installed daemon while testing the standalone CLI.
    cfg.fnox_profiles = vec!["rotation".into()];
    cfg.fnox_config_path = Some(home.join("fnox.toml").to_string_lossy().to_string());
    fs::write(home.join(".lingonberry/config.json"), serde_json::to_vec(&cfg).unwrap()).unwrap();
    fs::write(home.join("bin/fnox"), "#!/bin/sh\ncase \"$*\" in *'-P rotation'*) ;; *) exit 3;; esac\ncase \"$*\" in *'list'*) printf 'Key Provider\\nNIM_1 fake\\n';; *'get NIM_1'*) printf 'sk-fake-new-private\\n';; *) exit 4;; esac\n").unwrap();
    fs::set_permissions(home.join("bin/fnox"), fs::Permissions::from_mode(0o700)).unwrap();
}

fn cli(home: &Path, dry_run: bool, env_override: bool) -> String {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lingonberry-core"));
    cmd.env_clear().env("HOME", home).env("LINGONBERRY_HOME", home.join(".lingonberry"))
        .env("PATH", format!("{}:/usr/bin:/bin", home.join("bin").display()))
        .args(["keys", "refresh"]);
    if dry_run { cmd.arg("--dry-run"); }
    if env_override { cmd.env("NIM_1", "sk-fake-env-private"); }
    let result = cmd.output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(!output.contains("sk-"));
    assert!(!String::from_utf8_lossy(&result.stderr).contains("sk-"));
    output
}

#[test]
fn cli_profiles_environment_backups_and_noop() {
    let home = tempfile::tempdir().unwrap();
    fixture(home.path());
    let path = home.path().join("settings.json");
    let old = fs::read(&path).unwrap();
    let expected = "store:settings.json|google.key unchanged\nstore:settings.json|nvidia.key changed\n";
    assert_eq!(cli(home.path(), true, false), expected);
    assert_eq!(fs::read(&path).unwrap(), old);
    assert_eq!(cli(home.path(), false, false), expected);
    let doc: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(doc["nvidia"]["key"], "sk-fake-new-private");
    assert_eq!(doc["google"]["key"], "fake-untouched");
    assert_eq!(doc["unrelated"], 42);
    let backup = fs::read_dir(home.path()).unwrap().map(|e| e.unwrap().path())
        .find(|p| p.file_name().unwrap().to_string_lossy().starts_with("settings.json.backup-")).unwrap();
    assert_eq!(fs::read(backup).unwrap(), old);
    let count = fs::read_dir(home.path()).unwrap().count();
    assert!(cli(home.path(), false, false).lines().all(|l| l.ends_with("unchanged")));
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), count);
    cli(home.path(), false, true);
    let doc: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(doc["nvidia"]["key"], "sk-fake-env-private");
}

#[tokio::test]
async fn http_refresh_is_redacted_and_only_apply_clears_cooldowns() {
    use axum::{body::{Body, to_bytes}, http::Request};
    use tower::ServiceExt;
    use lingonberry_core::{config::Config, server::{AppState, build_router}, storage::SqliteStore};
    let home = tempfile::tempdir().unwrap();
    fixture(home.path());
    // This integration binary owns its environment; CLI tests use env_clear child processes.
    for (name, _) in std::env::vars_os() {
        if lingonberry_core::discovery::provider_for_env(&name.to_string_lossy()).is_some() {
            std::env::remove_var(name);
        }
    }
    std::env::set_var("HOME", home.path());
    std::env::set_var("LINGONBERRY_HOME", home.path().join(".lingonberry"));
    std::env::set_var("PATH", format!("{}:/usr/bin:/bin", home.path().join("bin").display()));
    std::env::set_var("LINGONBERRY_API_TOKEN", "fake-owner-token");
    let cfg: Config = serde_json::from_slice(&fs::read(home.path().join(".lingonberry/config.json")).unwrap()).unwrap();
    let disc = lingonberry_core::discovery::scan_discovery();
    let state = AppState::new(cfg, disc, SqliteStore::open_in_memory().unwrap());
    let slot = "store:settings.json|nvidia.key";
    state.registry.release_key(slot, false, Some(60));
    let cooling = || state.registry.key_status().into_iter().find(|k| k.name == slot).unwrap().cooling_remaining_s;
    assert!(cooling() > 0);
    for (uri, dry_run) in [("/api/keys/refresh?dry_run=true", true), ("/api/keys/refresh", false)] {
        let response = build_router(state.clone()).oneshot(Request::builder().method("POST").uri(uri)
            .header("authorization", format!("Bearer {}", state.api_token)).body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        let body = to_bytes(response.into_body(), 10000).await.unwrap();
        let text = std::str::from_utf8(&body).unwrap();
        assert!(!text.contains("sk-"));
        assert!(text.contains("changed"));
        if dry_run { assert!(cooling() > 0); }
        else { assert_eq!(cooling(), 0); }
    }
}
