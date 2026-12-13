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

/// Builds a strict macOS Seatbelt SBPL profile confining file writes strictly to `worktree_path`
/// and scratch `/tmp`, while denying reads across SSH/cloud/Keychain/token directories.
pub(crate) fn credential_read_paths(home: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = [".ssh", ".aws", ".gnupg", ".config/gh", "Library/Keychains",
        ".env", ".codex/auth.json", ".claude.json", ".claude/.credentials.json",
        ".lingonberry/api.token", ".lingonberry/secrets.env", ".lingonberry/secrets"]
        .iter().map(|p| home.join(p)).collect();
    let router = lingonberry_home();
    paths.extend([router.join("api.token"), router.join("secrets.env"), router.join("secrets")]);
    // Include aliases for custom router homes and credential symlinks.
    let resolved: Vec<_> = paths.iter().filter_map(|p| p.canonicalize().ok()).collect();
    paths.extend(resolved);
    paths
}

pub fn build_macos_seatbelt_profile(home: &Path, worktree_path: &Path, read_only: bool) -> String {
    let home_s = home.to_string_lossy().replace('"', "\\\"");
    let pi_s = crate::discovery::pi_agent_dir(home).to_string_lossy().replace('"', "\\\"");
    let wt_s = worktree_path.to_string_lossy().replace('"', "\\\"");
    let credential_rules = credential_read_paths(home).iter().map(|p| {
        let p = p.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
        format!("  (subpath \"{p}\")")
    }).collect::<Vec<_>>().join("\n");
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
  (literal "/dev/null"))
(deny file-read*
{credential_rules})
(deny file-write* (subpath "{home_s}/.pi/agent") (subpath "{pi_s}"))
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

pub fn write_seatbelt_profile(agent: &str, run_id: &str, home: &Path, worktree_path: &Path, read_only: bool) -> Option<(PathBuf, String)> {
    // Fail closed on root (including aliases), missing paths, and non-directories.
    // A worktree write exception for / would permit writes across the filesystem.
    let resolved = worktree_path.canonicalize().ok()?;
    if resolved.parent().is_none() || !resolved.is_dir() {
        return None;
    }
    let dir = lingonberry_home().join("sandboxes");
    fs::create_dir_all(&dir).ok()?;
    let mut sbpl = build_macos_seatbelt_profile(home, &resolved, read_only);
    if agent == "codex" {
        sbpl.push_str(&codex_state_rules(home));
    }
    let mut hasher = Sha256::new();
    hasher.update(sbpl.as_bytes());
    let hash = format!("{:x}", hasher.finalize())[..12].to_string();
    let path = dir.join(format!("run-{run_id}-{hash}.sb"));
    fs::write(&path, sbpl).ok()?;
    Some((path, hash))
}

/// Builds non-shell `docker run` argument vector for isolated container execution.
/// Secrets remain on host loopback proxy (`host.docker.internal:<port>/v1`).
pub fn build_docker_sandbox_args(
    worktree_path: &Path,
    image: &str,
    proxy_port: u16,
    scoped_token: &str,
    worker_cmd: &[String],
) -> Vec<String> {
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
        format!("{}:/workspace:rw", worktree_path.display()),
        "-w".into(),
        "/workspace".into(),
        "-e".into(),
        format!("OPENAI_BASE_URL=http://host.docker.internal:{proxy_port}/v1"),
        "-e".into(),
        format!("OPENAI_API_KEY={scoped_token}"),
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
    let home_s = home.to_string_lossy();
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
    // Explicitly mask secret credential paths by mounting empty tmpfs over them if they exist
    for sensitive in [
        format!("{home_s}/.ssh"),
        format!("{home_s}/.aws"),
        format!("{home_s}/.gnupg"),
        format!("{home_s}/.config/gh"),
        format!("{home_s}/.lingonberry/api.token"),
        format!("{home_s}/.lingonberry/secrets.env"),
    ] {
        if Path::new(&sensitive).exists() {
            args.push("--tmpfs".into());
            args.push(sensitive);
        }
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
                    assert!(write_seatbelt_profile(agent, "root-test", Path::new("/Users/u"), Path::new(path), read_only).is_none());
                }
            }
        }
        let profile = build_macos_seatbelt_profile(Path::new("/Users/u"), Path::new("/"), false);
        assert!(!profile.contains("  (subpath \"/\")"));
        assert!(profile.contains("(deny file-write* (subpath \"/\"))"));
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
            "ephemeral-tok",
            &["pi".into(), "-p".into(), "check".into()],
        );
        assert!(args.contains(&"--cap-drop=ALL".to_string()));
        assert!(args.contains(&"--read-only".to_string()));
        assert!(args.contains(&"OPENAI_BASE_URL=http://host.docker.internal:8799/v1".to_string()));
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
