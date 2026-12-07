use crate::config::Config;
use crate::storage::SqliteStore;
use crate::types::{EnvScope, TrustedWorkspace, WorkspaceTrustStatus};
use anyhow::Result;
use chrono::Utc;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn canonical_workspace_path(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

pub fn project_hash_for_path(p: &Path) -> String {
    let mut hasher = Sha256::new();
    hasher.update(canonical_workspace_path(p).to_string_lossy().as_bytes());
    let hex = format!("{:x}", hasher.finalize());
    hex.chars().take(10).collect()
}

fn sha256_file(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Some(format!("{:x}", hasher.finalize()))
}

pub fn compute_workspace_digests(dir: &Path) -> (Option<String>, Option<String>) {
    let fnox_toml = dir.join("fnox.toml");
    let fnox_sha = sha256_file(&fnox_toml);
    // One framed digest covers every implicit workspace credential source, including
    // absence (adding/removing a source must also invalidate trust).
    let mut hasher = Sha256::new();
    for source in [".lingonberry/config.json", ".env", ".lingonberry/env"] {
        hasher.update(source.as_bytes());
        match sha256_file(&dir.join(source)) {
            Some(digest) => { hasher.update([1]); hasher.update(digest.as_bytes()); }
            None => hasher.update([0]),
        }
    }
    let manifest_sha = Some(format!("{:x}", hasher.finalize()));
    (fnox_sha, manifest_sha)
}

pub fn check_workspace_trust(dir: &Path, store: &SqliteStore) -> WorkspaceTrustStatus {
    let canonical = canonical_workspace_path(dir);
    let path_str = canonical.to_string_lossy().into_owned();
    let project_hash = project_hash_for_path(&canonical);
    let has_fnox = canonical.join("fnox.toml").exists();
    let has_local_env = canonical.join(".env").exists() || canonical.join(".lingonberry").join("env").exists();
    let has_local_skills = canonical.join(".lingonberry").join("skills").exists();
    let (cur_fnox_sha, cur_manifest_sha) = compute_workspace_digests(&canonical);

    if let Some(record) = store.get_trusted_workspace(&path_str) {
        if record.fnox_sha256 != cur_fnox_sha || record.manifest_sha256 != cur_manifest_sha {
            return WorkspaceTrustStatus {
                path: path_str,
                project_hash,
                has_fnox_config: has_fnox,
                has_local_env,
                has_local_skills,
                trusted: false,
                status: "digest_changed".into(),
                fnox_profiles: record.fnox_profiles,
                reason: "fnox.toml or workspace manifest changed since last trust approval; re-run `lingonberry-core trust`".into(),
            };
        }
        return WorkspaceTrustStatus {
            path: path_str,
            project_hash,
            has_fnox_config: has_fnox,
            has_local_env,
            has_local_skills,
            trusted: true,
            status: "trusted".into(),
            fnox_profiles: record.fnox_profiles,
            reason: "Cryptographic digest verified against trusted workspace registry.".into(),
        };
    }

    if !has_fnox && !has_local_env && !has_local_skills {
        return WorkspaceTrustStatus {
            path: path_str,
            project_hash,
            has_fnox_config: false,
            has_local_env: false,
            has_local_skills: false,
            trusted: false,
            status: "no_project_secrets".into(),
            fnox_profiles: Vec::new(),
            reason: "Workspace has no local fnox.toml, .env, or .lingonberry/skills overrides.".into(),
        };
    }

    WorkspaceTrustStatus {
        path: path_str,
        project_hash,
        has_fnox_config: has_fnox,
        has_local_env,
        has_local_skills,
        trusted: false,
        status: "untrusted".into(),
        fnox_profiles: Vec::new(),
        reason: "Project-local secrets/skills detected but workspace is untrusted; run `lingonberry-core trust` to opt in.".into(),
    }
}

pub fn trust_workspace_dir(
    dir: &Path,
    profiles: Vec<String>,
    store: &SqliteStore,
) -> Result<TrustedWorkspace> {
    let canonical = canonical_workspace_path(dir);
    let path_str = canonical.to_string_lossy().into_owned();
    let project_hash = project_hash_for_path(&canonical);
    let (fnox_sha256, manifest_sha256) = compute_workspace_digests(&canonical);
    let now = Utc::now().to_rfc3339();
    let ws = TrustedWorkspace {
        path: path_str,
        project_hash,
        fnox_sha256,
        manifest_sha256,
        fnox_profiles: profiles,
        trusted_at: now.clone(),
        last_verified_at: now,
    };
    store.upsert_trusted_workspace(&ws)?;
    Ok(ws)
}

/// Locates `fnox` across standard macOS, Linux, mise shim, and cargo paths.
pub fn find_fnox_binary() -> Option<PathBuf> {
    if let Ok(p) = which::which("fnox") {
        return Some(p);
    }
    let mut candidates = vec![
        PathBuf::from("/opt/homebrew/bin/fnox"),
        PathBuf::from("/usr/local/bin/fnox"),
    ];
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join(".local/share/mise/shims/fnox"));
        candidates.push(home.join(".local/bin/fnox"));
        candidates.push(home.join(".cargo/bin/fnox"));
    }
    candidates.into_iter().find(|p| p.exists())
}

/// Builds deterministic, non-interactive `fnox` CLI arguments following jdx/fnox precedence:
/// `fnox [--non-interactive] [-c <config>] [-P <p1,p2>] <subcommand...>`
pub fn build_fnox_args(
    subcmd: &[&str],
    config_path: Option<&str>,
    profiles: &[String],
    non_interactive: bool,
) -> Vec<String> {
    let mut args = Vec::new();
    if non_interactive {
        args.push("--non-interactive".to_string());
    }
    if let Some(cfg) = config_path.map(str::trim).filter(|s| !s.is_empty()) {
        args.push("-c".to_string());
        args.push(cfg.to_string());
    }
    let clean_profiles: Vec<String> = profiles
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if !clean_profiles.is_empty() {
        args.push("-P".to_string());
        args.push(clean_profiles.join(","));
    }
    for s in subcmd {
        args.push((*s).to_string());
    }
    args
}

/// Executes `fnox` in either a verified trusted workspace directory (with project `fnox.toml`)
/// or `$HOME` when global-only, enforcing `FNOX_NON_INTERACTIVE=1` so background daemons never hang.
pub fn run_fnox_scoped(subcmd: &[&str], scope: &EnvScope) -> Option<String> {
    let bin = find_fnox_binary()?;
    let run_dir = if scope.trusted {
        scope
            .cwd
            .as_deref()
            .map(PathBuf::from)
            .filter(|p| p.exists())
            .or_else(dirs::home_dir)?
    } else if scope.fnox_config_path.is_some() {
        scope
            .cwd
            .as_deref()
            .map(PathBuf::from)
            .filter(|p| p.exists())
            .or_else(dirs::home_dir)?
    } else {
        dirs::home_dir()?
    };

    let args = build_fnox_args(
        subcmd,
        scope.fnox_config_path.as_deref(),
        &scope.fnox_profiles,
        scope.fnox_non_interactive,
    );

    let mut cmd = Command::new(bin);
    cmd.args(&args)
        .current_dir(run_dir)
        .stdin(std::process::Stdio::null());
    if scope.fnox_non_interactive {
        cmd.env("FNOX_NON_INTERACTIVE", "1");
    }
    let out = cmd.output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn resolve_env_scope(
    cwd: Option<&Path>,
    profiles_override: &[String],
    fnox_config_override: Option<&str>,
    extra_env_files: &[String],
    cfg: &Config,
    store: &SqliteStore,
) -> EnvScope {
    let canonical_cwd = cwd.map(canonical_workspace_path);
    let trust = canonical_cwd
        .as_ref()
        .map(|p| check_workspace_trust(p, store));

    let trusted = trust.as_ref().map(|t| t.trusted).unwrap_or(false);
    let mut profiles = if !profiles_override.is_empty() {
        profiles_override.to_vec()
    } else if let Some(ref t) = trust {
        if t.trusted && !t.fnox_profiles.is_empty() {
            t.fnox_profiles.clone()
        } else {
            cfg.fnox_profiles.clone()
        }
    } else {
        cfg.fnox_profiles.clone()
    };
    profiles.retain(|p| !p.trim().is_empty());

    let fnox_config_path = fnox_config_override
        .map(str::to_string)
        .or_else(|| {
            if trusted {
                canonical_cwd
                    .as_ref()
                    .map(|d| d.join("fnox.toml"))
                    .filter(|p| p.exists())
                    .map(|p| p.to_string_lossy().into_owned())
            } else {
                None
            }
        })
        .or_else(|| cfg.fnox_config_path.clone());

    EnvScope {
        cwd: canonical_cwd.map(|p| p.to_string_lossy().into_owned()),
        project_hash: trust.map(|t| t.project_hash),
        trusted,
        fnox_config_path,
        fnox_profiles: profiles,
        extra_env_files: extra_env_files.to_vec(),
        fnox_non_interactive: cfg.fnox_non_interactive,
    }
}

/// Scans dotenv files inside a trusted workspace + explicit env files (returns key NAMES only).
pub fn scan_scoped_env_key_names(scope: &EnvScope) -> BTreeMap<String, Vec<String>> {
    let mut files: Vec<PathBuf> = scope.extra_env_files.iter().map(PathBuf::from).collect();
    if scope.trusted {
        if let Some(ref cwd) = scope.cwd {
            let p = PathBuf::from(cwd);
            files.push(p.join(".env"));
            files.push(p.join(".lingonberry").join("env"));
        }
    }
    let mut keys: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for file in files {
        let Ok(content) = fs::read_to_string(&file) else {
            continue;
        };
        for raw in content.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let name = k.trim().strip_prefix("export ").unwrap_or(k.trim()).trim();
                let val = v.trim().trim_matches('"').trim_matches('\'');
                if val.is_empty() {
                    continue;
                }
                if let Some(prov) = crate::discovery::provider_for_env(name) {
                    let list = keys.entry(prov).or_default();
                    if !list.iter().any(|x| x == name) {
                        list.push(name.to_string());
                    }
                }
            }
        }
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_fnox_flags_with_profiles_and_non_interactive() {
        let args = build_fnox_args(
            &["get", "NIM_1"],
            Some("/repo/fnox.toml"),
            &["staging".into(), "nvidia".into()],
            true,
        );
        assert_eq!(
            args,
            vec![
                "--non-interactive",
                "-c",
                "/repo/fnox.toml",
                "-P",
                "staging,nvidia",
                "get",
                "NIM_1"
            ]
        );
    }

    #[test]
    fn security_trust_covers_all_workspace_credentials() {
        let store = SqliteStore::open_in_memory().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir(tmp.path().join(".lingonberry")).unwrap();
        let sources = [".env", ".lingonberry/env", ".lingonberry/config.json", "fnox.toml"];
        for source in sources {
            fs::write(tmp.path().join(source), "fixture").unwrap();
        }
        for source in sources {
            trust_workspace_dir(tmp.path(), vec![], &store).unwrap();
            assert!(check_workspace_trust(tmp.path(), &store).trusted);
            fs::write(tmp.path().join(source), "changed").unwrap();
            assert_eq!(check_workspace_trust(tmp.path(), &store).status, "digest_changed", "{source}");
            fs::write(tmp.path().join(source), "fixture").unwrap();
        }
    }

    #[test]
    fn workspace_trust_detects_digest_tampering() {
        let store = SqliteStore::open_in_memory().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let fnox = tmp.path().join("fnox.toml");
        fs::write(&fnox, "[secrets]\nNIM_1 = \"dummy\"\n").unwrap();

        let initial = check_workspace_trust(tmp.path(), &store);
        assert!(!initial.trusted);
        assert_eq!(initial.status, "untrusted");

        trust_workspace_dir(tmp.path(), vec!["dev".into()], &store).unwrap();
        let trusted = check_workspace_trust(tmp.path(), &store);
        assert!(trusted.trusted);
        assert_eq!(trusted.status, "trusted");
        assert_eq!(trusted.fnox_profiles, vec!["dev".to_string()]);

        // Mutating fnox.toml invalidates trust automatically
        fs::write(&fnox, "[secrets]\nNIM_1 = \"tampered\"\n").unwrap();
        let after_edit = check_workspace_trust(tmp.path(), &store);
        assert!(!after_edit.trusted);
        assert_eq!(after_edit.status, "digest_changed");
    }
}
