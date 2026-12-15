use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;
use uuid::Uuid;

use crate::types::CapabilitiesCatalog;

/// Accepts whole seconds written as `60` or `60.0` (the older core wrote floats).
fn whole_secs<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<u64, D::Error> {
    let v = f64::deserialize(d)?;
    if v.is_finite() && v >= 0.0 && v.fract() == 0.0 {
        Ok(v as u64)
    } else {
        Err(serde::de::Error::custom("expected a whole number of seconds"))
    }
}

/// How a dispatcher that is allowed to spend owner keys behaves.
/// `live` = call the provider and store the real answer. `simulate` = record a labelled stub.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExecutionMode {
    Live,
    Simulate,
}

impl Default for ExecutionMode {
    fn default() -> Self {
        ExecutionMode::Live
    }
}

fn default_true() -> bool {
    true
}
fn default_rerank_enabled_default_true() -> Option<bool> {
    Some(true)
}

fn default_cli_timeout_s() -> u64 {
    300
}

fn default_quiet_start() -> u8 {
    23
}

fn default_quiet_end() -> u8 {
    7
}

fn default_idle_min_s() -> u64 {
    900
}

fn default_overnight_max_runs() -> usize {
    5
}

/// A worker the owner defines in config instead of code: any command-line agent or script that takes a
/// prompt. Argument templates may use `{prompt}`, `{model}` and `{cwd}`.
///
/// ```json
/// {"id": "aider", "bin": "aider", "args": ["--message", "{prompt}", "--yes"],
///  "model_args": ["--model", "{model}"], "write_access": true}
/// ```
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct CustomAgent {
    /// Worker id used to pin it (`worker=<id>`); also the agent name in receipts.
    pub id: String,
    /// Executable name on PATH, or an absolute path.
    pub bin: String,
    /// Arguments for every run. Must contain `{prompt}` somewhere, or the prompt is appended last.
    #[serde(default)]
    pub args: Vec<String>,
    /// Extra arguments added only when a model is requested.
    #[serde(default)]
    pub model_args: Vec<String>,
    /// Extra arguments added only for read-only runs (e.g. a plan-only flag).
    #[serde(default)]
    pub read_only_args: Vec<String>,
    /// Whether the agent may edit files in its worktree.
    #[serde(default)]
    pub write_access: bool,
    /// `local` (default, a subscription or local tool), `free_tier` or `metered_paid`.
    #[serde(default)]
    pub cost_tier: Option<String>,
    /// Pin-only: never chosen by automatic routing. Default true, so a new agent is opt-in per call.
    #[serde(default = "default_true")]
    pub pin_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// Owner-defined workers (see `CustomAgent`); lets any CLI agent or script run through the router.
    #[serde(default)]
    pub custom_agents: Vec<CustomAgent>,
    pub port: u16,
    pub default_worker: String,
    pub max_inflight_per_key: usize,
    /// Default calls per minute for any provider not listed in provider_rpm. Conservative on purpose.
    pub rpm_per_key: usize,
    /// Per-provider calls per minute. NVIDIA NIM is 40 (owner-confirmed limit).
    #[serde(default = "default_provider_rpm")]
    pub provider_rpm: BTreeMap<String, usize>,
    #[serde(deserialize_with = "whole_secs")]
    pub cooldown_s: u64,
    #[serde(deserialize_with = "whole_secs")]
    pub lease_wait_s: u64,
    pub excluded_agents: Vec<String>,
    /// Owner-key dispatch mode. `simulate` keeps the old 2.4s stub (tests, dry runs).
    #[serde(default)]
    pub execution: ExecutionMode,
    /// Require explicit `--approve` / owner approval before spending metered/paid keys.
    #[serde(default = "default_true")]
    pub paid_keys_require_approval: bool,
    /// Initial execution window, clamped to 5..=3600 seconds at dispatch.
    /// Active runs extend by stall_timeout_s up to the per-run execution_timeout_s cap.
    #[serde(default = "default_cli_timeout_s")]
    pub cli_timeout_s: u64,
    /// Opt-in Overnight / Idle mode settings (free/local only unless budget > 0 & approved).
    #[serde(default)]
    pub overnight_enabled: bool,
    #[serde(default = "default_quiet_start")]
    pub overnight_quiet_start_hour: u8,
    #[serde(default = "default_quiet_end")]
    pub overnight_quiet_end_hour: u8,
    #[serde(default = "default_idle_min_s")]
    pub overnight_idle_min_s: u64,
    #[serde(default = "default_overnight_max_runs")]
    pub overnight_max_runs_per_night: usize,
    #[serde(default)]
    pub overnight_budget_usd: f64,
    /// Optional per-key or per-provider tier overrides: "local" | "free_tier" | "metered_paid".
    #[serde(default)]
    pub key_tiers: BTreeMap<String, String>,
    /// Uninstalled external ("cold") skill directories indexed lazily in SQLite FTS5 without bloating caller context.
    #[serde(default)]
    pub skill_vault_paths: Vec<String>,
    /// Additional directories scanned for markdown/JSON prompt library templates.
    #[serde(default)]
    pub prompt_library_paths: Vec<String>,
    /// Default fnox profiles (-P) applied inside trusted workspaces.
    #[serde(default)]
    pub fnox_profiles: Vec<String>,
    /// Explicit global or custom fnox.toml config path (-c).
    #[serde(default)]
    pub fnox_config_path: Option<String>,
    /// Pass --non-interactive and FNOX_NON_INTERACTIVE=1 when resolving fnox secrets in daemon mode.
    #[serde(default = "default_true")]
    pub fnox_non_interactive: bool,
    /// Optional path to a custom capability profile catalog JSON.
    #[serde(default)]
    pub capabilities_config_path: Option<String>,
    /// Data hygiene retention window in days for runs/receipts/tickets.
    #[serde(default = "default_hygiene_retention_days")]
    pub hygiene_retention_days: u64,
    /// Data hygiene age cutoff in days for pruning inactive git worktrees.
    #[serde(default = "default_hygiene_worktree_days")]
    pub hygiene_worktree_days: u64,
    /// Allowlisted owner channel user/chat IDs authorized to control Lingonberry remotely.
    #[serde(default)]
    pub owner_channel_ids: Vec<String>,
    /// Automatically propose skill/steering patches on recurring failures or stalls.
    #[serde(default = "default_true")]
    pub hermes_auto_propose: bool,
    /// Automatically apply verified low-risk steering patches when enabled.
    #[serde(default)]
    pub hermes_auto_apply_passed: bool,
    /// Execution watchdog inactivity window after cli_timeout_s (default 120 seconds).
    #[serde(default = "default_stall_timeout_s")]
    pub stall_timeout_s: u64,
    /// Auto-promote complex/critical prompts with disjoint targets into multi-branch DAGs (opt-in).
    #[serde(default)]
    pub auto_promote_dag: bool,
    /// Harness-neutral asset directories (skills, commands, hooks, loops, agents) scanned for unified FTS5 lookup.
    #[serde(default = "default_user_asset_roots")]
    pub user_asset_roots: Vec<String>,
    /// Owner natural-language phrase aliases per skill/command/hook/loop/agent id or name.
    #[serde(default)]
    pub skill_aliases: BTreeMap<String, Vec<String>>,
    /// Subagent delegation gate (PreToolUse on Agent/Task): "off" | "advise" | "enforce".
    /// advise = inject the router's pick as context; enforce = deny the first generic spawn.
    #[serde(default = "default_delegation_mode")]
    pub delegation_mode: String,
    /// Legacy UI preference, retained for config compatibility. Selection still requires
    /// explicit per-request egress approval; this flag alone cannot enable NIM calls.
    /// `None` means enabled by default; `Some(false)` is a hard block that even `--rerank`
    /// cannot override.
    #[serde(default = "default_rerank_enabled_default_true")]
    pub rerank_enabled: Option<bool>,
    /// Reranker model id (defaults to nvidia/nemotron-3.5-rerank-1b).
    #[serde(default = "default_rerank_model")]
    pub rerank_model: String,
    /// Inject earlier run outputs ("recall") into new worker prompts. Off by default: those
    /// outputs may be private and the prompt goes to an external provider.
    #[serde(default)]
    pub recall_injection: bool,
    /// Let NVIDIA NIM models choose skills in `brief`. Off by default: the task text and asset
    /// descriptions leave the machine.
    #[serde(default)]
    pub smart_select: bool,
    /// Declarative per-worker capabilities + cost tiers loaded from capabilities.json.
    #[serde(default)]
    pub capabilities_catalog: CapabilitiesCatalog,
}

fn default_hygiene_retention_days() -> u64 {
    30
}

fn default_hygiene_worktree_days() -> u64 {
    7
}

fn default_stall_timeout_s() -> u64 {
    120
}

fn default_rerank_model() -> String {
    "nvidia/nemotron-3.5-rerank-1b".to_string()
}

fn default_user_asset_roots() -> Vec<String> {
    vec![
        "~/.claude/skills".into(),
        "~/.claude/commands".into(),
        "~/.claude/agents".into(),
        "~/.codex/skills".into(),
        "~/.config/opencode/skills".into(),
        "~/.config/opencode/commands".into(),
        "~/.agent-skills".into(),
        // Agent Skills cross-client directory (agentskills.io client guide) and plugin-provided skills.
        "~/.agents/skills".into(),
        "~/.claude/plugins/cache".into(),
    ]
}

fn default_provider_rpm() -> BTreeMap<String, usize> {
    [("nim".to_string(), 40)].into_iter().collect()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            custom_agents: Vec::new(),
            port: 8799,
            default_worker: "pi".to_string(),
            max_inflight_per_key: 3,
            rpm_per_key: 30,
            provider_rpm: default_provider_rpm(),
            cooldown_s: 60,
            lease_wait_s: 30,
            excluded_agents: vec!["cline".to_string(), "claude".to_string()],
            execution: ExecutionMode::Live,
            paid_keys_require_approval: true,
            cli_timeout_s: default_cli_timeout_s(),
            overnight_enabled: false,
            overnight_quiet_start_hour: default_quiet_start(),
            overnight_quiet_end_hour: default_quiet_end(),
            overnight_idle_min_s: default_idle_min_s(),
            overnight_max_runs_per_night: default_overnight_max_runs(),
            overnight_budget_usd: 0.0,
            key_tiers: BTreeMap::new(),
            skill_vault_paths: Vec::new(),
            prompt_library_paths: Vec::new(),
            fnox_profiles: Vec::new(),
            fnox_config_path: None,
            fnox_non_interactive: true,
            capabilities_config_path: None,
            hygiene_retention_days: default_hygiene_retention_days(),
            hygiene_worktree_days: default_hygiene_worktree_days(),
            owner_channel_ids: Vec::new(),
            hermes_auto_propose: true,
            hermes_auto_apply_passed: false,
            stall_timeout_s: default_stall_timeout_s(),
            auto_promote_dag: false,
            user_asset_roots: default_user_asset_roots(),
            skill_aliases: BTreeMap::new(),
            delegation_mode: default_delegation_mode(),
            rerank_enabled: Some(true),
            rerank_model: default_rerank_model(),
            recall_injection: false,
            smart_select: false,
            capabilities_catalog: CapabilitiesCatalog::default(),
        }
    }
}

fn default_delegation_mode() -> String {
    "advise".to_string()
}

pub fn lingonberry_home() -> PathBuf {
    if let Ok(custom) = std::env::var("LINGONBERRY_HOME") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    // Unit tests must never write into the owner's real state directory.
    if cfg!(test) {
        return std::env::temp_dir().join(format!("lingonberry-test-{}", std::process::id()));
    }
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".lingonberry")
}

pub fn config_path() -> PathBuf {
    lingonberry_home().join("config.json")
}

/// Expand a leading `~` to the home dir; otherwise return the path unchanged.
fn expand_tilde(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest).to_string_lossy().to_string();
        }
        return path.to_string();
    }
    if path == "~" {
        return dirs::home_dir()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
    }
    path.to_string()
}

pub fn api_token_path() -> PathBuf {
    lingonberry_home().join("api.token")
}

pub fn proxy_token_path() -> PathBuf {
    lingonberry_home().join("proxy.token")
}

/// Create with private permissions before exposing contents; never follow a file symlink.
fn open_private_file(path: &std::path::Path, writable: bool) -> std::io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true).write(writable).create(writable);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // O_NOFOLLOW on the supported Unix platforms (Linux and macOS/BSD).
        let nofollow = if cfg!(target_os = "linux") { 0x20000 } else { 0x100 };
        options.mode(0o600).custom_flags(nofollow);
    }
    if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(std::io::Error::other("credential symlink refused"));
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(std::io::Error::other("credential must be a regular file"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if writable {
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
        } else if metadata.permissions().mode() & 0o077 != 0 {
            return Err(std::io::Error::other("credential must be owner-only"));
        }
    }
    Ok(file)
}

pub(crate) fn write_private_file(path: &std::path::Path, contents: &str) -> std::io::Result<()> {
    let mut file = open_private_file(path, true)?;
    file.set_len(0)?;
    file.write_all(contents.as_bytes())
}

/// Ensures an owner-only (`0600`) loopback bearer token exists in `~/.lingonberry/api.token`
/// (or `$LINGONBERRY_API_TOKEN` when overridden in controlled tests).
pub fn ensure_api_token() -> Result<String> {
    let token = load_api_token()?;
    crate::discovery::register_router_token(&token);
    Ok(token)
}

fn load_api_token() -> Result<String> {
    if let Ok(env_tok) = std::env::var("LINGONBERRY_API_TOKEN") {
        let t = env_tok.trim();
        if !t.is_empty() {
            return Ok(t.to_string());
        }
    }
    let path = api_token_path();
    // Sandboxed MCP clients can authenticate to the running daemon with read-only state access.
    if let Ok(mut file) = open_private_file(&path, false) {
        let mut existing = String::new();
        if file.read_to_string(&mut existing).is_ok() && existing.trim().len() >= 16 {
            return Ok(existing.trim().to_owned());
        }
    }
    fs::create_dir_all(lingonberry_home())?;
    let mut file = open_private_file(&path, true)?;
    let mut existing = String::new();
    if file.read_to_string(&mut existing).is_ok() {
        let trimmed = existing.trim();
        if trimmed.len() >= 16 {
            return Ok(trimmed.to_string());
        }
    }
    let tok = format!(
        "{}{}",
        Uuid::new_v4().simple(),
        Uuid::new_v4().simple()
    );
    use std::io::{Seek, SeekFrom};
    file.set_len(0)?;
    file.seek(SeekFrom::Start(0))?;
    writeln!(file, "{tok}")?;
    Ok(tok)
}

/// Ensures an unprivileged worker proxy bearer token exists in `~/.lingonberry/proxy.token` (0600).
/// Child worker processes (such as Pi or subagents) receive this token rather than the owner's `api.token`.
/// The server restricts this proxy token strictly to `/v1/*` proxy calls and rejects admin/dispatch endpoints.
pub fn ensure_proxy_token() -> Result<String> {
    let token = load_proxy_token()?;
    crate::discovery::register_router_token(&token);
    Ok(token)
}

fn load_proxy_token() -> Result<String> {
    if let Ok(env_tok) = std::env::var("LINGONBERRY_PROXY_TOKEN") {
        let t = env_tok.trim();
        if !t.is_empty() {
            return Ok(t.to_string());
        }
    }
    let home = lingonberry_home();
    fs::create_dir_all(&home)?;
    let path = proxy_token_path();
    let mut file = open_private_file(&path, true)?;
    let mut existing = String::new();
    if file.read_to_string(&mut existing).is_ok() {
        let trimmed = existing.trim();
        if trimmed.len() >= 16 {
            return Ok(trimmed.to_string());
        }
    }
    let tok = format!(
        "px_{}{}",
        Uuid::new_v4().simple(),
        Uuid::new_v4().simple()
    );
    use std::io::{Seek, SeekFrom};
    file.set_len(0)?;
    file.seek(SeekFrom::Start(0))?;
    writeln!(file, "{tok}")?;
    Ok(tok)
}


pub fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn validate_config(cfg: &Config) -> Result<()> {
    let mut errors = Vec::new();
    if cfg.port == 0 {
        errors.push("port must be 1..65535");
    }
    if cfg.max_inflight_per_key == 0 {
        errors.push("max_inflight_per_key must be >= 1");
    }
    if cfg.rpm_per_key == 0 {
        errors.push("rpm_per_key must be >= 1");
    }
    if cfg.cooldown_s == 0 {
        errors.push("cooldown_s must be >= 1");
    }
    if cfg.cli_timeout_s == 0 {
        errors.push("cli_timeout_s must be >= 1");
    }
    if cfg.default_worker.trim().is_empty() {
        errors.push("default_worker cannot be empty");
    }
    if !errors.is_empty() {
        bail!("invalid config.json: {}", errors.join("; "));
    }
    Ok(())
}

pub fn load_config() -> Result<Config> {
    let path = config_path();
    if !path.exists() {
        return Ok(Config::default());
    }
    let text = fs::read_to_string(&path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    let mut cfg: Config = serde_json::from_str(&text)
        .with_context(|| format!("failed to parse {}", path.display()))?;
    // Load the declarative capabilities catalog from ~/.lingonberry/capabilities.json
    // (or the path named in capabilities_config_path).
    if let Some(catalog_path) = &cfg.capabilities_config_path {
        let catalog_path = expand_tilde(catalog_path);
        if std::path::Path::new(&catalog_path).exists() {
            let text = fs::read_to_string(&catalog_path)
                .with_context(|| format!("failed to read {}", catalog_path))?;
            let catalog: CapabilitiesCatalog = serde_json::from_str(&text)
                .with_context(|| format!("failed to parse capabilities catalog {}", catalog_path))?;
            cfg.capabilities_catalog = catalog;
        }
    }
    // Fall back to the conventional ~/.lingonberry/capabilities.json when no path is set.
    else {
        let default_catalog_path = lingonberry_home().join("capabilities.json");
        if default_catalog_path.exists() {
            let text = fs::read_to_string(&default_catalog_path)
                .with_context(|| format!("failed to read {}", default_catalog_path.display()))?;
            let catalog: CapabilitiesCatalog = serde_json::from_str(&text)
                .with_context(|| format!("failed to parse capabilities catalog {}", default_catalog_path.display()))?;
            cfg.capabilities_catalog = catalog;
        }
    }
    validate_config(&cfg)?;
    Ok(cfg)
}

pub fn save_config(cfg: &Config) -> Result<PathBuf> {
    validate_config(cfg)?;
    let home = lingonberry_home();
    fs::create_dir_all(&home)?;
    fs::create_dir_all(home.join("logs"))?;
    let path = config_path();
    let json = serde_json::to_string_pretty(cfg)?;
    fs::write(&path, format!("{json}\n"))?;
    Ok(path)
}

pub fn write_default_config(force: bool) -> Result<PathBuf> {
    let home = lingonberry_home();
    fs::create_dir_all(&home)?;
    fs::create_dir_all(home.join("logs"))?;
    let path = config_path();
    if !path.exists() || force {
        let json = serde_json::to_string_pretty(&Config::default())?;
        fs::write(&path, format!("{json}\n"))?;
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn credential_fixture(name: &str) -> Option<tempfile::TempDir> {
        if std::env::var("LB_CREDENTIAL_TEST").as_deref() == Ok(name) {
            return None;
        }
        let tmp = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &format!("config::tests::{name}"), "--nocapture"])
            .env("LB_CREDENTIAL_TEST", name)
            .env("LINGONBERRY_HOME", tmp.path().join("router"))
            .env_remove("LINGONBERRY_API_TOKEN")
            .env_remove("LINGONBERRY_PROXY_TOKEN")
            .output().unwrap();
        assert!(output.status.success(), "{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        Some(tmp)
    }

    #[cfg(unix)]
    fn create_fixture_credentials() {
        ensure_api_token().unwrap();
        ensure_proxy_token().unwrap();
        let disc = crate::types::DiscoveryData {
            agents: vec![], keys: BTreeMap::new(), providers: BTreeMap::new(),
            library_dirs: vec![], ssh_hosts: vec![], git_projects: vec![],
            browsers: vec![], stores: vec![], keychain_slots: vec![],
        };
        crate::discovery::configure_pi_rust(&lingonberry_home(), &disc).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn security_credential_modes_created_and_repaired() {
        use std::os::unix::fs::PermissionsExt;
        if credential_fixture("security_credential_modes_created_and_repaired").is_some() { return; }
        create_fixture_credentials();
        let paths = ["api.token", "proxy.token", "pi/agent/auth.json", "pi/agent/models.json"];
        for path in paths {
            let path = lingonberry_home().join(path);
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
            fs::set_permissions(path, fs::Permissions::from_mode(0o644)).unwrap();
        }
        create_fixture_credentials();
        for path in paths {
            assert_eq!(fs::metadata(lingonberry_home().join(path)).unwrap().permissions().mode() & 0o777,
                0o600, "loose mode not repaired: {path}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn security_credential_symlinks_refused() {
        use std::os::unix::fs::symlink;
        if credential_fixture("security_credential_symlinks_refused").is_some() { return; }
        create_fixture_credentials();
        let target = lingonberry_home().join("fixture-target");
        fs::write(&target, "fixture-content-long-enough").unwrap();
        for name in ["api.token", "proxy.token", "pi/agent/auth.json", "pi/agent/models.json"] {
            let path = lingonberry_home().join(name);
            fs::remove_file(&path).unwrap();
            symlink(&target, &path).unwrap();
            let rejected = match name {
                "api.token" => ensure_api_token().is_err(),
                "proxy.token" => ensure_proxy_token().is_err(),
                _ => {
                    let disc = crate::types::DiscoveryData {
                        agents: vec![], keys: BTreeMap::new(), providers: BTreeMap::new(),
                        library_dirs: vec![], ssh_hosts: vec![], git_projects: vec![],
                        browsers: vec![], stores: vec![], keychain_slots: vec![],
                    };
                    crate::discovery::configure_pi_rust(&lingonberry_home(), &disc).is_err()
                }
            };
            assert!(rejected, "symlink accepted: {name}");
            assert!(fs::read(&target).unwrap() == b"fixture-content-long-enough", "symlink target changed");
            fs::remove_file(path).unwrap();
            create_fixture_credentials();
        }
    }

    #[test]
    fn default_config_is_valid() {
        let cfg = Config::default();
        assert!(validate_config(&cfg).is_ok());
        assert_eq!(cfg.port, 8799);
        assert!(!cfg.recall_injection);
        assert_eq!(cfg.max_inflight_per_key, 3);
        assert_eq!(cfg.execution, ExecutionMode::Live);
        assert!(cfg.paid_keys_require_approval);
        assert_eq!(cfg.cli_timeout_s, 300);
        assert!(!cfg.overnight_enabled);
        assert_eq!(cfg.rerank_enabled, Some(true));
    }

    #[test]
    fn execution_mode_is_optional_and_lowercase() {
        let json = r#"{"port":8799,"default_worker":"pi","max_inflight_per_key":3,
            "rpm_per_key":30,"cooldown_s":60,"lease_wait_s":30,"excluded_agents":[]}"#;
        let cfg: Config = serde_json::from_str(json).expect("missing execution must default");
        assert_eq!(cfg.execution, ExecutionMode::Live);
        assert_eq!(cfg.rerank_enabled, Some(true));
        let sim: Config = serde_json::from_str(&json.replace(
            "\"excluded_agents\":[]",
            "\"excluded_agents\":[],\"execution\":\"simulate\"",
        ))
        .unwrap();
        assert_eq!(sim.execution, ExecutionMode::Simulate);
    }

    #[test]
    fn config_written_with_float_seconds_still_loads() {
        let json = r#"{"port":8799,"default_worker":"pi","max_inflight_per_key":3,
            "rpm_per_key":30,"cooldown_s":60.0,"lease_wait_s":30.0,"excluded_agents":["cline"]}"#;
        let cfg: Config = serde_json::from_str(json).expect("float seconds must parse");
        assert_eq!(cfg.cooldown_s, 60);
        assert_eq!(cfg.lease_wait_s, 30);
    }

    #[test]
    fn fractional_seconds_are_rejected() {
        let json = r#"{"port":8799,"default_worker":"pi","max_inflight_per_key":3,
            "rpm_per_key":30,"cooldown_s":1.5,"lease_wait_s":30,"excluded_agents":[]}"#;
        assert!(serde_json::from_str::<Config>(json).is_err());
    }

    #[test]
    fn invalid_zero_port_rejected() {
        let mut cfg = Config::default();
        cfg.port = 0;
        assert!(validate_config(&cfg).is_err());
    }

    #[test]
    fn constant_time_eq_works() {
        assert!(constant_time_eq("abc123", "abc123"));
        assert!(!constant_time_eq("abc123", "abc124"));
        assert!(!constant_time_eq("abc", "abcd"));
    }

    #[test]
    fn proxy_token_path_is_scoped() {
        let p = proxy_token_path();
        assert!(p.ends_with("proxy.token"));
    }
}

