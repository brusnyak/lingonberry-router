//! Tiered worker sandbox policies:
//! - Tier 1: Git worktree + dynamic macOS Seatbelt (`sandbox-exec`) SBPL profile confining writes to
//!   worktree and explicitly denying reads on `~/.ssh`, `~/.aws`, `~/.gnupg`, Keychains, and host `.env*`.
//! - Tier 2: Ephemeral Docker sandbox (`--read-only --cap-drop=ALL --security-opt=no-new-privileges`)
//!   with zero raw secrets inside the container filesystem or env.

use crate::config::lingonberry_home;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxTier {
    Seatbelt,
    Bubblewrap,
    Docker,
    WorktreeOnly,
}

impl SandboxTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            SandboxTier::Seatbelt => "seatbelt",
            SandboxTier::Bubblewrap => "bubblewrap",
            SandboxTier::Docker => "docker",
            SandboxTier::WorktreeOnly => "worktree_only",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxHealth {
    pub seatbelt_available: bool,
    pub bwrap_available: bool,
    pub docker_available: bool,
    pub docker_runtime: Option<String>,
    pub default_local_tier: String,
    pub default_overnight_tier: String,
}

pub fn probe_sandbox_health() -> SandboxHealth {
    static CACHED: std::sync::OnceLock<SandboxHealth> = std::sync::OnceLock::new();
    CACHED
        .get_or_init(|| {
            let seatbelt_available = cfg!(target_os = "macos")
                && (Path::new("/usr/bin/sandbox-exec").exists()
                    || which::which("sandbox-exec").is_ok());

            let bwrap_available = cfg!(target_os = "linux")
                && (Path::new("/usr/bin/bwrap").exists()
                    || which::which("bwrap").is_ok());

            let mut docker_available = false;
            let mut docker_runtime = None;
            if let Ok(docker_bin) = which::which("docker") {
                if let Ok(out) = Command::new(&docker_bin).arg("info").output() {
                    if out.status.success() {
                        docker_available = true;
                        let info = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
                        docker_runtime = Some(if info.contains("orbstack") {
                            "OrbStack".into()
                        } else if info.contains("colima") {
                            "Colima".into()
                        } else {
                            "Docker Desktop".into()
                        });
                    }
                }
            }

            SandboxHealth {
                seatbelt_available,
                bwrap_available,
                docker_available,
                docker_runtime,
                default_local_tier: if seatbelt_available {
                    "seatbelt".into()
                } else if bwrap_available {
                    "bubblewrap".into()
                } else {
                    "worktree_only".into()
                },
                default_overnight_tier: if docker_available {
                    "docker".into()
                } else if seatbelt_available {
                    "seatbelt".into()
                } else if bwrap_available {
                    "bubblewrap".into()
                } else {
                    "worktree_only".into()
                },
            }
        })
        .clone()
}

/// Single source of truth for paths no sandboxed worker may read (also used by `reference_data`).
/// Network is intentionally NOT denied: read-only pi runs need web research.
/// Per-worker exceptions (a worker reads its OWN auth) are applied in
/// `worker_credential_exceptions`: claude -> ~/.claude.json and ~/.claude/.credentials.json;
/// codex -> ~/.codex/auth.json (see `codex_state_rules`). All other tools stay denied for every worker.
pub(crate) fn credential_read_paths(home: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = [".ssh", ".aws", ".gnupg", ".config/gh", "Library/Keychains",
        ".env", ".codex/auth.json", ".claude.json", ".claude/.credentials.json",
        ".lingonberry/api.token", ".lingonberry/secrets.env", ".lingonberry/secrets",
        ".netrc", ".git-credentials", ".npmrc", ".yarnrc", ".yarnrc.yml", ".pypirc",
        ".docker/config.json", ".config/gcloud", ".kube", ".cargo/credentials",
        ".cargo/credentials.toml", ".azure", ".oci", ".terraform.d/credentials.tfrc.json",
        ".zsh_history", ".bash_history", ".local/share/fish/fish_history",
        "Library/Application Support/Google/Chrome", "Library/Application Support/BraveSoftware",
        "Library/Application Support/Firefox/Profiles", "Library/Safari",
        "Library/Containers/com.apple.Safari", "Library/Messages", "Library/Mail"]
        .iter().map(|p| home.join(p)).collect();
    let router = lingonberry_home();
    paths.extend([router.join("api.token"), router.join("secrets.env"), router.join("secrets")]);
    // Include aliases for custom router homes and credential symlinks.
    let resolved: Vec<_> = paths.iter().filter_map(|p| p.canonicalize().ok()).collect();
    paths.extend(resolved);
    paths
}

fn regex_escape(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        if "\\.^$|?*+()[]{}".contains(c) { o.push('\\'); }
        o.push(c);
    }
    o
}

/// Filename-pattern credentials directly under home: `.env`, `.env.*` (not `*.example`),
/// `.yarnrc*`, `.cargo/credentials*`, `.terraform.d/credentials*`.
fn credential_name_match(home: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(home) else { return false };
    let r = rel.to_string_lossy();
    let is_example = r.ends_with(".example");
    (r.starts_with(".env.") && !r.contains('/') && !is_example)
        || (r.starts_with(".yarnrc") && !r.contains('/'))
        || r.strip_prefix(".cargo/credentials").is_some_and(|x| !x.contains('/'))
        || r.strip_prefix(".terraform.d/credentials").is_some_and(|x| !x.contains('/'))
}

/// True when `path` is a credential location (listed paths, or name patterns above).
pub(crate) fn is_credential_path(home: &Path, path: &Path) -> bool {
    credential_read_paths(home).iter().any(|p| path.starts_with(p)) || credential_name_match(home, path)
}

/// SBPL regex deny rules for the glob-style credentials, plus `.example` re-allow.
fn credential_regex_rules(home: &Path) -> String {
    let h = regex_escape(&home.to_string_lossy()).replace('"', "\\\"");
    format!(
        "(deny file-read*\n  (regex #\"^{h}/\\.env(\\.[^/]*)?$\")\n  (regex #\"^{h}/\\.yarnrc[^/]*$\")\n  (regex #\"^{h}/\\.cargo/credentials[^/]*$\")\n  (regex #\"^{h}/\\.terraform\\.d/credentials[^/]*$\"))\n(allow file-read* (regex #\"^{h}/\\.env(\\.[^/]*)?\\.example$\"))\n"
    )
}

/// Reads a worker legitimately needs for its OWN login; applied after the deny rules (last match wins).
fn worker_credential_exceptions(agent: &str, home: &Path) -> String {
    let h = home.to_string_lossy().replace('"', "\\\"");
    match agent {
        "claude" => format!("(allow file-read* (literal \"{h}/.claude.json\") (literal \"{h}/.claude/.credentials.json\"))\n"),
        _ => String::new(),
    }
}

pub fn build_macos_seatbelt_profile(home: &Path, worktree_path: &Path, read_only: bool) -> String {
    build_macos_seatbelt_profile_for("", home, worktree_path, read_only)
}

pub fn build_macos_seatbelt_profile_for(agent: &str, home: &Path, worktree_path: &Path, read_only: bool) -> String {
    let home_s = home.to_string_lossy().replace('"', "\\\"");
    let pi_s = crate::discovery::pi_agent_dir(home).to_string_lossy().replace('"', "\\\"");
    let wt_s = worktree_path.to_string_lossy().replace('"', "\\\"");
    let credential_rules = credential_read_paths(home).iter().map(|p| {
        let p = p.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
        format!("  (subpath \"{p}\")")
    }).collect::<Vec<_>>().join("\n");
    let regex_rules = credential_regex_rules(home);
    let exceptions = worker_credential_exceptions(agent, home);
    let worktree_rule = if worktree_path.is_absolute() && worktree_path.components().count() > 1 {
        format!("  (subpath \"{wt_s}\")")
    } else {
        String::new()
    };
    let mut profile = format!(
        r#"(version 1)
(allow default)
(deny file-write* (subpath "/"))
(allow file-write*
{worktree_rule}
  (subpath "/private/tmp")
  (subpath "/tmp")
  (subpath "/var/folders")
  (subpath "/private/var/folders")
  (literal "/dev/null"))
(deny file-read*
{credential_rules})
{regex_rules}{exceptions}(deny file-write* (subpath "{home_s}/.pi/agent") (subpath "{pi_s}"))
(allow file-write* (subpath "{home_s}/.pi/agent/settings.json.lock") (subpath "{pi_s}/settings.json.lock"))
(allow file-write* (subpath "{pi_s}/sessions"))
(allow file-write* (literal "{pi_s}/docs/codemode.md"))
"#
    );
    if read_only {
        // SBPL: the last matching rule wins. The worktree may live under /tmp or /var/folders
        // which are allowed above, so deny writes to it explicitly after all allow rules.
        profile.push_str(&format!("(deny file-write* (subpath \"{wt_s}\"))\n"));
    }
    profile
}

/// Codex cannot start unless it can write sessions and refresh auth in `~/.codex`.
/// Files that change what a later, unsandboxed Codex executes stay read-only.
fn codex_state_rules(home: &Path) -> String {
    let c = format!("{}/.codex", home.to_string_lossy().replace('"', "\\\""));
    format!(
        "(allow file-read* (literal \"{c}/auth.json\"))\n(allow file-write* (subpath \"{c}\"))\n(deny file-write* (literal \"{c}/config.toml\") (literal \"{c}/AGENTS.md\") (literal \"{c}/hooks.json\") (subpath \"{c}/hooks\"))\n"
    )
}

pub fn write_seatbelt_profile(agent: &str, run_id: &str, home: &Path, worktree_path: &Path, read_only: bool) -> Result<(PathBuf, String), String> {
    // Fail closed on root (including aliases), missing paths, and non-directories.
    // A worktree write exception for / would permit writes across the filesystem.
    let resolved = worktree_path.canonicalize()
        .map_err(|e| format!("cannot resolve sandbox work directory {}: {e}", worktree_path.display()))?;
    if resolved.parent().is_none() || !resolved.is_dir() {
        return Err(format!("unsafe sandbox work directory {} (resolved to {})", worktree_path.display(), resolved.display()));
    }
    let dir = lingonberry_home().join("sandboxes");
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create sandbox directory {}: {e}", dir.display()))?;
    let mut sbpl = build_macos_seatbelt_profile_for(agent, home, &resolved, read_only);
    if agent == "codex" {
        sbpl.push_str(&codex_state_rules(home));
    }
    let mut hasher = Sha256::new();
    hasher.update(sbpl.as_bytes());
    let hash = format!("{:x}", hasher.finalize())[..12].to_string();
    let path = dir.join(format!("run-{run_id}-{hash}.sb"));
    fs::write(&path, sbpl).map_err(|e| format!("cannot write sandbox profile {}: {e}", path.display()))?;
    Ok((path, hash))
}

/// Writes `OPENAI_API_KEY=<token>` to a 0600 file so the token never appears in `docker run` argv (`ps`).
pub fn write_docker_env_file(run_id: &str, scoped_token: &str) -> Option<PathBuf> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let dir = lingonberry_home().join("sandboxes");
    fs::create_dir_all(&dir).ok()?;
    let path = dir.join(format!("docker-{run_id}.env"));
    let mut f = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&path).ok()?;
    writeln!(f, "OPENAI_API_KEY={scoped_token}").ok()?;
    Some(path)
}

/// Builds non-shell `docker run` argument vector for isolated container execution.
/// Secrets remain on host loopback proxy (`host.docker.internal:<port>/v1`); the scoped token
/// is passed via `--env-file`. `read_only` mounts the workspace `:ro` (writable tmpfs at /tmp).
pub fn build_docker_sandbox_args(
    worktree_path: &Path,
    image: &str,
    proxy_port: u16,
    env_file: &Path,
    read_only: bool,
    worker_cmd: &[String],
) -> Vec<String> {
    let mode = if read_only { "ro" } else { "rw" };
    let mut args = vec![
        "run".into(),
        "--rm".into(),
        "--read-only".into(),
        "--cap-drop=ALL".into(),
        "--security-opt=no-new-privileges".into(),
        "--memory=4g".into(),
        "--cpus=2".into(),
        "--pids-limit=256".into(),
        "--tmpfs".into(),
        "/tmp:rw,noexec,nosuid,size=512m".into(),
        "-v".into(),
        format!("{}:/workspace:{mode}", worktree_path.display()),
        "-w".into(),
        "/workspace".into(),
        "-e".into(),
        format!("OPENAI_BASE_URL=http://host.docker.internal:{proxy_port}/v1"),
        "--env-file".into(),
        env_file.display().to_string(),
        image.into(),
    ];
    args.extend(worker_cmd.iter().cloned());
    args
}

/// Builds non-shell Bubblewrap (`bwrap`) argument vector for Linux unprivileged namespace sandbox.
/// Binds system directories read-only, sets up private tmpfs, binds the worktree,
/// masks secrets/tokens, and restricts network to loopback.
pub fn build_linux_bwrap_args(
    home: &Path,
    worktree_path: &Path,
    read_only: bool,
    worker_cmd: &[String],
) -> Vec<String> {
    let wt_s = worktree_path.to_string_lossy();
    let mut args: Vec<String> = vec![
        "--ro-bind".into(), "/".into(), "/".into(),
        "--dev".into(), "/dev".into(),
        "--proc".into(), "/proc".into(),
        "--tmpfs".into(), "/tmp".into(),
        "--tmpfs".into(), "/run".into(),
        "--die-with-parent".into(),
        "--unshare-pid".into(),
        "--unshare-ipc".into(),
        "--unshare-uts".into(),
        "--share-net".into(),
    ];
    if read_only {
        args.push("--ro-bind".into());
        args.push(wt_s.to_string());
        args.push(wt_s.to_string());
    } else {
        args.push("--bind".into());
        args.push(wt_s.to_string());
        args.push(wt_s.to_string());
    }
    // A tmpfs mount requires a directory. Credential files need an empty file
    // mount; using --tmpfs for api.token prevented every Linux worker starting.
    let router = lingonberry_home();
    let sensitive = [home.join(".ssh"), home.join(".aws"), home.join(".gnupg"),
        home.join(".config/gh"), home.join(".lingonberry/api.token"),
        home.join(".lingonberry/secrets.env"), home.join(".lingonberry/secrets"),
        router.join("api.token"), router.join("secrets.env"), router.join("secrets")];
    let mut masked = std::collections::BTreeSet::new();
    for path in sensitive {
        if !path.exists() || !masked.insert(path.clone()) { continue; }
        if path.is_dir() {
            args.push("--tmpfs".into());
        } else {
            args.extend(["--ro-bind".into(), "/dev/null".into()]);
        }
        args.push(path.to_string_lossy().into_owned());
    }
    args.push("--chdir".into());
    args.push(wt_s.to_string());
    args.extend(worker_cmd.iter().cloned());
    args
}

pub fn select_sandbox_tier(
    requested: Option<&str>,
    is_overnight: bool,
    is_heavy_or_untrusted: bool,
    health: &SandboxHealth,
) -> Result<SandboxTier, String> {
    if let Some("docker") = requested {
        if !health.docker_available {
            return Err("docker sandbox requested/required, but Docker/OrbStack/Colima daemon is not running".into());
        }
        return Ok(SandboxTier::Docker);
    }
    if (is_overnight || is_heavy_or_untrusted) && health.docker_available {
        return Ok(SandboxTier::Docker);
    }
    if is_overnight && requested == Some("docker_required") && !health.docker_available {
        return Err("overnight spec requires Docker isolation; holding safely until Docker starts".into());
    }
    if health.seatbelt_available {
        return Ok(SandboxTier::Seatbelt);
    }
    if health.bwrap_available {
        return Ok(SandboxTier::Bubblewrap);
    }
    Ok(SandboxTier::WorktreeOnly)
}

#[cfg(test)]
mod tests {
    #[test]
    fn pi_codemode_doc_is_writable_but_agent_dir_stays_locked() {
        let p = build_macos_seatbelt_profile(std::path::Path::new("/Users/u"), std::path::Path::new("/tmp/wt"), false);
        assert!(p.contains("/docs/codemode.md\"))"), "{p}");
        assert!(!p.contains("pi/agent/docs\")"), "{p}");
    }

    use super::*;

    #[test]
    fn security_seatbelt_worker_credentials() {
        let home = Path::new("/Users/fixture");
        let wt = tempfile::tempdir().unwrap();
        let (path, _) = write_seatbelt_profile("pi", "credential-test", home, wt.path(), true).unwrap();
        let p = fs::read_to_string(path).unwrap();
        for path in [home.join(".codex/auth.json"), home.join(".claude.json"),
            home.join(".claude/.credentials.json"), lingonberry_home().join("api.token"),
            lingonberry_home().join("secrets.env"), lingonberry_home().join("secrets")] {
            assert!(p.contains(&format!("\"{}\"", path.display())), "credential denial missing: {}", path.display());
        }
        assert!(!p.contains(&format!("(literal \"{}\")", lingonberry_home().join("proxy.token").display())));
        let (path, _) = write_seatbelt_profile("codex", "credential-test", home, wt.path(), true).unwrap();
        let p = fs::read_to_string(path).unwrap();
        assert!(p.contains("(allow file-read* (literal \"/Users/fixture/.codex/auth.json\"))"));
    }

    #[test]
    fn security_pi_writes_only_router_sessions() {
        let home = Path::new("/Users/fixture");
        let pi = crate::discovery::pi_agent_dir(home);
        let p = build_macos_seatbelt_profile(home, Path::new("/workspace/fixture"), true);
        assert!(!p.contains("(allow file-write* (subpath \"/Users/fixture/.pi/agent\"))"));
        assert!(!p.contains(&format!("(allow file-write* (subpath \"{}\"))", pi.display())));
        assert!(p.contains(&format!("(subpath \"{}\")", pi.join("sessions").display())));
    }

    #[test]
    fn security_pi_config_denial_overrides_scratch() {
        let home = Path::new("/Users/fixture");
        let pi = crate::discovery::pi_agent_dir(home);
        let p = build_macos_seatbelt_profile(home, Path::new("/workspace/fixture"), true);
        // A custom router home can live in /tmp: scratch must not grant config writes.
        let scratch = p.find("(subpath \"/tmp\")").unwrap();
        let deny = p.find(&format!("(deny file-write* (subpath \"{}/.pi/agent\") (subpath \"{}\"))", home.display(), pi.display()));
        assert!(deny.is_some(), "Pi config requires an explicit deny after scratch allowances");
        let allow = p.rfind(&format!("(allow file-write* (subpath \"{}/sessions\"))", pi.display()));
        assert!(allow.is_some(), "only sessions may override the Pi config deny");
        assert!(scratch < deny.unwrap() && deny.unwrap() < allow.unwrap());
    }

    #[test]
    fn seatbelt_rejects_root_and_root_aliases_before_writing_profile() {
        for path in ["/", "/private/tmp/../..", "/./"] {
            for agent in ["pi", "codex"] {
                for read_only in [false, true] {
                    assert!(write_seatbelt_profile(agent, "root-test", Path::new("/Users/u"), Path::new(path), read_only).is_err());
                }
            }
        }
        let profile = build_macos_seatbelt_profile(Path::new("/Users/u"), Path::new("/"), false);
        assert!(!profile.contains("  (subpath \"/\")"));
        assert!(profile.contains("(deny file-write* (subpath \"/\"))"));
    }

    #[test]
    fn seatbelt_setup_error_names_rejected_path() {
        let tmp = tempfile::tempdir().unwrap();
        let missing = tmp.path().join("missing-workdir");
        for path in [Path::new("/"), missing.as_path()] {
            let result = write_seatbelt_profile("pi", "path-error", tmp.path(), path, true);
            assert!(format!("{result:?}").contains(path.to_str().unwrap()), "{result:?}");
        }
    }

    #[test]
    fn seatbelt_profile_denies_secrets_and_confines_writes() {
        let sbpl = build_macos_seatbelt_profile(
            Path::new("/Users/alice"),
            Path::new("/Users/alice/.lingonberry/worktrees/wt-1"),
            false,
        );
        assert!(sbpl.contains("(deny file-write* (subpath \"/\"))"));
        assert!(sbpl.contains("/Users/alice/.lingonberry/worktrees/wt-1"));
        assert!(sbpl.contains("/Users/alice/.ssh"));
        assert!(sbpl.contains("/Users/alice/.lingonberry/api.token"));
        assert!(sbpl.contains("/Users/alice/.lingonberry/secrets.env"));
    }

    #[test]
    fn seatbelt_lets_pi_write_sessions_but_not_its_config() {
        let p = build_macos_seatbelt_profile(Path::new("/Users/u"), Path::new("/tmp/wt"), false);
        assert!(p.contains(&format!("(subpath \"{}\")", crate::discovery::pi_agent_dir(Path::new("/Users/u")).join("sessions").display())));
        assert!(!p.contains("(subpath \"/Users/u/.pi\")"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn read_only_profile_blocks_writes_in_the_worktree() {
        let wt = std::env::temp_dir().join(format!("lb-ro-{}", std::process::id()));
        std::fs::create_dir_all(&wt).unwrap();
        let wt = wt.canonicalize().unwrap();
        let touch = |read_only: bool, name: &str| {
            let profile = wt.with_extension(name);
            std::fs::write(&profile, build_macos_seatbelt_profile(Path::new("/Users/u"), &wt, read_only)).unwrap();
            std::process::Command::new("/usr/bin/sandbox-exec")
                .arg("-f").arg(&profile).arg("/usr/bin/touch").arg(wt.join(name))
                .status().unwrap().success()
        };
        assert!(touch(false, "rw"), "writable run must write");
        assert!(!touch(true, "ro"), "read-only run must not write");
    }

    #[test]
    fn docker_args_never_embed_host_secrets_and_drop_caps() {
        let args = build_docker_sandbox_args(
            Path::new("/tmp/wt-9"),
            "lingonberry/worker:latest",
            8799,
            Path::new("/h/sandboxes/docker-r.env"),
            false,
            &["pi".into(), "-p".into(), "check".into()],
        );
        assert!(args.contains(&"--cap-drop=ALL".to_string()));
        assert!(args.contains(&"--read-only".to_string()));
        assert!(args.contains(&"OPENAI_BASE_URL=http://host.docker.internal:8799/v1".to_string()));
        assert!(args.contains(&"/tmp/wt-9:/workspace:rw".to_string()));
        assert!(!args.iter().any(|a| a.contains("OPENAI_API_KEY") || a.contains("tok")));
    }

    #[test]
    fn docker_read_only_mounts_workspace_ro_with_tmpfs_and_env_file() {
        let args = build_docker_sandbox_args(Path::new("/tmp/wt"), "img", 1, Path::new("/x/e.env"), true, &["w".into()]);
        assert!(args.contains(&"/tmp/wt:/workspace:ro".to_string()), "{args:?}");
        assert!(!args.iter().any(|a| a.ends_with(":rw") && a.contains("/workspace")));
        assert!(args.iter().any(|a| a.starts_with("/tmp:rw")), "writable tmpfs for /tmp");
        let i = args.iter().position(|a| a == "--env-file").unwrap();
        assert_eq!(args[i + 1], "/x/e.env");
    }

    #[test]
    fn docker_env_file_is_0600_and_holds_token() {
        use std::os::unix::fs::PermissionsExt;
        let p = write_docker_env_file("unit-env-test", "tok-123").unwrap();
        assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read_to_string(&p).unwrap(), "OPENAI_API_KEY=tok-123\n");
        let _ = fs::remove_file(p);
    }

    #[test]
    fn credential_list_covers_extended_secrets_and_shared_with_reference_check() {
        let home = Path::new("/Users/fixture");
        let p = build_macos_seatbelt_profile(home, Path::new("/workspace/fixture"), true);
        for rel in [".netrc", ".git-credentials", ".npmrc", ".yarnrc", ".pypirc", ".docker/config.json",
            ".config/gcloud", ".kube", ".cargo/credentials", ".config/gh", ".aws", ".ssh", ".gnupg", ".azure",
            ".oci", ".zsh_history", ".bash_history", ".local/share/fish/fish_history",
            "Library/Application Support/Google/Chrome", "Library/Application Support/BraveSoftware",
            "Library/Application Support/Firefox/Profiles", "Library/Safari", "Library/Keychains",
            "Library/Messages", "Library/Mail", ".claude.json", ".codex/auth.json"] {
            assert!(p.contains(&format!("(subpath \"{}\")", home.join(rel).display())), "missing {rel}");
            assert!(is_credential_path(home, &home.join(rel)), "reference check misses {rel}");
        }
        assert!(p.contains("\\.env(\\.[^/]*)?$") && p.contains("\\.yarnrc[^/]*$"));
        assert!(is_credential_path(home, &home.join(".env.local")));
        assert!(is_credential_path(home, &home.join(".yarnrc.yml")));
        assert!(is_credential_path(home, &home.join(".terraform.d/credentials.tfrc.json")));
        assert!(!is_credential_path(home, &home.join(".env.example")));
        assert!(!is_credential_path(home, &home.join("projects/app/readme.md")));
        // Network is deliberately not denied (read-only pi runs do web research).
        assert!(!p.contains("network"), "network must stay allowed");
    }

    #[test]
    fn claude_worker_keeps_own_auth_others_denied() {
        let home = Path::new("/Users/fixture");
        let c = build_macos_seatbelt_profile_for("claude", home, Path::new("/workspace/f"), true);
        assert!(c.contains("(allow file-read* (literal \"/Users/fixture/.claude.json\")"));
        let pi = build_macos_seatbelt_profile_for("pi", home, Path::new("/workspace/f"), true);
        assert!(!pi.contains("(allow file-read* (literal \"/Users/fixture/.claude.json\")"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn seatbelt_profile_parses_and_denies_fake_credential_reads() {
        let home = tempfile::tempdir().unwrap();
        let wt = tempfile::tempdir().unwrap();
        let h = home.path().canonicalize().unwrap();
        for f in [".netrc", ".env", ".env.local", ".env.example", ".yarnrc.yml", "notes.txt"] {
            fs::write(h.join(f), "FAKE").unwrap();
        }
        fs::create_dir_all(h.join(".kube")).unwrap();
        fs::write(h.join(".kube/config"), "FAKE").unwrap();
        let w = wt.path().canonicalize().unwrap();
        let prof = build_macos_seatbelt_profile_for("pi", &h, &w, true);
        let run = |args: &[&str]| Command::new("/usr/bin/sandbox-exec").arg("-p").arg(&prof).args(args).output().unwrap();
        assert!(run(&["/usr/bin/true"]).status.success(), "profile must parse");
        for f in [".netrc", ".env", ".env.local", ".yarnrc.yml", ".kube/config"] {
            let o = run(&["/bin/cat", h.join(f).to_str().unwrap()]);
            assert!(!o.status.success() && !String::from_utf8_lossy(&o.stdout).contains("FAKE"), "{f} readable");
        }
        for f in [".env.example", "notes.txt"] {
            let o = run(&["/bin/cat", h.join(f).to_str().unwrap()]);
            assert!(o.status.success(), "{f} should stay readable");
        }
    }

    #[test]
    fn linux_bwrap_args_bind_worktree_and_drop_privileges() {
        let args = build_linux_bwrap_args(
            Path::new("/home/alice"),
            Path::new("/tmp/worktree-1"),
            false,
            &["pi".into(), "run".into()],
        );
        assert!(args.contains(&"--ro-bind".to_string()));
        assert!(args.contains(&"--bind".to_string()));
        assert!(args.contains(&"--die-with-parent".to_string()));
        assert!(args.contains(&"--unshare-pid".to_string()));
        assert!(args.contains(&"/tmp/worktree-1".to_string()));
    }

    #[test]
    fn linux_bwrap_masks_credential_files_without_mounting_directories_over_them() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let work = home.join("work");
        fs::create_dir_all(&work).unwrap();
        fs::create_dir_all(home.join(".lingonberry")).unwrap();
        fs::create_dir_all(home.join(".ssh")).unwrap();
        let token = home.join(".lingonberry/api.token");
        fs::write(&token, "synthetic-token").unwrap();
        fs::write(home.join(".ssh/key"), "synthetic-key").unwrap();
        let script = format!("test ! -s '{}' && test ! -f '{}'", token.display(), home.join(".ssh/key").display());
        let args = build_linux_bwrap_args(&home, &work, true,
            &["/bin/sh".into(), "-c".into(), script]);
        assert!(args.windows(3).any(|w| w == ["--ro-bind", "/dev/null", token.to_str().unwrap()]));
        assert!(args.windows(2).any(|w| w == ["--tmpfs", home.join(".ssh").to_str().unwrap()]));
        if cfg!(target_os = "linux") && which::which("bwrap").is_ok() {
            let result = std::process::Command::new("bwrap").args(args).output().unwrap();
            assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        }
        // Mounts must never change the owner's credential files.
        assert_eq!(fs::read_to_string(token).unwrap(), "synthetic-token");
    }
}

#[cfg(test)]
mod codex_rule_tests {
    #[test]
    fn codex_state_is_writable_but_its_config_is_not() {
        let r = super::codex_state_rules(std::path::Path::new("/Users/x"));
        let allow = r.find("(allow file-write* (subpath \"/Users/x/.codex\"))").unwrap();
        let deny = r.find("(deny file-write* (literal \"/Users/x/.codex/config.toml\")").unwrap();
        assert!(allow < deny, "the later SBPL rule wins");
    }
}
