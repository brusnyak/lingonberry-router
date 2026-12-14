use crate::config::{ensure_proxy_token, load_config};
use crate::harness::{ensure_mini_harness, infer_cost_tier, model_cost_tier, mini_harness_skills_dir};
use crate::keychain::{load_keychain_index, resolve_keychain_secret};
use crate::types::{Agent, DiscoveredWorker, DiscoveryData, KeyCostTier, Provider};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

pub const PI_NIM_MODEL: &str = "nvidia/nemotron-3.5-super-vl-120b-a12b";

const AGENT_BINS: &[&str] = &[
    "pi", "pi-rust", "claude", "codex", "opencode", "kilo", "cline", "goose", "omp", "hermes",
    "crush", "qwen",
];

const WRITE_AGENTS: &[&str] = &[
    "pi", "pi-rust", "claude", "codex", "opencode", "kilo", "cline", "goose", "omp",
];

pub fn provider_for_env(name: &str) -> Option<String> {
    let n = name.trim().to_ascii_uppercase();
    if n == "NVIDIA_API_KEY" || (n.starts_with("NIM_") && n.len() > 4) {
        return Some("nim".into());
    }
    let exact = [
        ("GROQ_API_KEY", "groq"),
        ("XAI_API_KEY", "xai"),
        ("GROK_API_KEY", "xai"),
        ("GOOGLE_API_KEY", "google"),
        ("GEMINI_API_KEY", "google"),
        ("GOOGLE_STUDIO_API", "google"),
        ("GOOGLE_AI_STUDIO_API_KEY", "google"),
        ("OPENROUTER_API_KEY", "openrouter"),
        ("MOONSHOT_API_KEY", "kimi"),
        ("KIMI_API_KEY", "kimi"),
        ("QWEN_API_KEY", "qwen"),
        ("DASHSCOPE_API_KEY", "qwen"),
        ("DEEPSEEK_API_KEY", "deepseek"),
        ("MISTRAL_API_KEY", "mistral"),
        ("OPENAI_API_KEY", "openai"),
        ("ANTHROPIC_API_KEY", "anthropic"),
        ("TOGETHER_API_KEY", "together"),
        ("FIREWORKS_API_KEY", "fireworks"),
        ("CEREBRAS_API_KEY", "cerebras"),
        ("KILO_API_KEY", "kilo"),
        ("OPENCODE_API_KEY", "opencode"),
        ("OLLAMA_API_KEY", "ollama"),
    ];
    if let Some((_, p)) = exact.iter().find(|(k, _)| *k == n) {
        return Some((*p).into());
    }
    let suffix = "_API_KEY";
    if n.ends_with(suffix) && n.len() > suffix.len() {
        return Some(n[..n.len() - suffix.len()].to_ascii_lowercase());
    }
    None
}

pub fn known_provider(id: &str) -> Option<(&'static str, Option<&'static str>, Option<&'static str>)> {
    match id {
        "nim" => Some((
            "https://integrate.api.nvidia.com/v1",
            Some("openai-completions"),
            Some(PI_NIM_MODEL),
        )),
        "openrouter" => Some((
            "https://openrouter.ai/api/v1",
            Some("openai-completions"),
            Some("nvidia/nemotron-3.5-super-vl:free"),
        )),
        "groq" => Some((
            "https://api.groq.com/openai/v1",
            Some("openai-completions"),
            Some("openai/gpt-oss-120b"),
        )),
        "anthropic" => Some((
            "https://api.anthropic.com/v1",
            Some("anthropic"),
            Some("claude-sonnet-4"),
        )),
        "openai" => Some(("https://api.openai.com/v1", Some("openai-completions"), Some("gpt-4.1"))),
        "mistral" => Some((
            "https://api.mistral.ai/v1",
            Some("openai-completions"),
            Some("mistral-large-latest"),
        )),
        "deepseek" => Some((
            "https://api.deepseek.com/v1",
            Some("openai-completions"),
            Some("deepseek-chat"),
        )),
        "together" => Some(("https://api.together.xyz/v1", Some("openai-completions"), None)),
        "fireworks" => Some(("https://api.fireworks.ai/inference/v1", Some("openai-completions"), None)),
        "cerebras" => Some((
            "https://api.cerebras.ai/v1",
            Some("openai-completions"),
            Some("llama-3.3-70b"),
        )),
        "xai" => Some(("https://api.x.ai/v1", Some("openai-completions"), Some("grok-3"))),
        "google" => Some((
            "https://generativelanguage.googleapis.com/v1beta/openai",
            Some("openai-completions"),
            Some("gemini-2.5-flash"),
        )),
        "kimi" => Some((
            "https://api.moonshot.ai/v1",
            Some("openai-completions"),
            Some("kimi-k2-0905-preview"),
        )),
        "qwen" => Some((
            "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
            Some("openai-completions"),
            Some("qwen-plus"),
        )),
        "ollama" => Some((
            "http://127.0.0.1:11434/v1",
            Some("openai-completions"),
            Some("qwen2.5-coder:7b"),
        )),
        "kilo" => Some((
            "https://api.kilo.ai/api/openrouter/v1",
            Some("openai-completions"),
            Some("kilo/free-auto"),
        )),
        "opencode" => Some((
            "https://opencode.ai/zen/v1",
            Some("openai-completions"),
            Some("opencode/big-pickle"),
        )),
        _ => None,
    }
}

/// Names from the `fnox list` table. The first column is the key name; values are never listed.
pub(crate) fn parse_fnox_list(table: &str) -> Vec<String> {
    table
        .lines()
        .filter_map(|l| l.split_whitespace().next())
        .filter(|n| *n != "Key" && is_env_name(n))
        .map(str::to_string)
        .collect()
}

fn is_env_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase())
        && name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// Runs `fnox` using the hierarchical, non-interactive `env_scope` runner.
/// When no scope is passed, executes safely from `$HOME` with config defaults.
fn fnox_output_scoped(args: &[&str], scope: Option<&crate::types::EnvScope>) -> Option<String> {
    if let Some(s) = scope {
        return crate::env_scope::run_fnox_scoped(args, s);
    }
    let cfg = load_config().ok();
    let default_scope = crate::types::EnvScope {
        cwd: None,
        project_hash: None,
        trusted: false,
        fnox_config_path: cfg.as_ref().and_then(|c| c.fnox_config_path.clone()),
        fnox_profiles: cfg.as_ref().map(|c| c.fnox_profiles.clone()).unwrap_or_default(),
        extra_env_files: Vec::new(),
        fnox_non_interactive: cfg.map(|c| c.fnox_non_interactive).unwrap_or(true),
    };
    crate::env_scope::run_fnox_scoped(args, &default_scope)
}

#[allow(dead_code)]
fn fnox_output(args: &[&str]) -> Option<String> {
    fnox_output_scoped(args, None)
}

/// Values fetched from fnox or scoped env files by this process, kept in memory only so output can be redacted.
static FNOX_RESOLVED: std::sync::Mutex<BTreeMap<String, String>> = std::sync::Mutex::new(BTreeMap::new());

fn resolve_fnox_value_scoped(name: &str, scope: Option<&crate::types::EnvScope>) -> Option<String> {
    if !is_env_name(name) {
        return None;
    }
    let value = fnox_output_scoped(&["get", name], scope)?.trim().to_string();
    if value.is_empty() {
        return None;
    }
    FNOX_RESOLVED.lock().unwrap().insert(name.to_string(), value.clone());
    Some(value)
}

/// macOS TCC-protected locations (relative to home). Touching them from an app-attributed
/// process triggers privacy prompts, so default discovery must never read them.
pub const TCC_PROTECTED_DIRS: &[&str] = &[
    "Desktop", "Documents", "Downloads", "Movies", "Music", "Pictures",
    "Library/Mail", "Library/Messages", "Library/Safari", "Library/Mobile Documents",
    "Library/Containers", "Library/Group Containers", "Library/Application Support/AddressBook",
    "Library/Calendars", "Library/Photos",
];

/// Roots scanned for git projects. Defaults are unprotected; extra roots (including
/// protected ones) only come from the explicit opt-in file `~/.lingonberry/project-roots.json`
/// (a JSON array of paths relative to home).
pub fn project_roots(home: &Path) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = ["Developer", "Projects", "code", "src"]
        .iter()
        .map(|d| home.join(d))
        .collect();
    if let Ok(text) = fs::read_to_string(home.join(".lingonberry").join("project-roots.json")) {
        if let Ok(extra) = serde_json::from_str::<Vec<String>>(&text) {
            roots.extend(extra.iter().map(|p| home.join(p)));
        }
    }
    roots
}

pub fn env_files(home: &Path) -> Vec<PathBuf> {
    vec![
        home.join(".env"),
        home.join(".config").join("lingonberry").join("env"),
    ]
}

pub(crate) fn read_env_var_from_file(path: &Path, target_name: &str) -> Option<String> {
    let content = fs::read_to_string(path).ok()?;
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let key_name = k.trim().strip_prefix("export ").unwrap_or(k.trim()).trim();
            let val = crate::stores::text_value(v, '=');
            if key_name == target_name && !val.is_empty() {
                if looks_secret(key_name) && val.len() >= 8 {
                    FNOX_RESOLVED
                        .lock()
                        .unwrap()
                        .insert(key_name.to_string(), val.to_string());
                }
                return Some(val.to_string());
            }
        }
    }
    None
}

/// Resolves a key value at dispatch time from macOS Keychain, project-scoped trusted `fnox`/dotenv,
/// process env, ~/.env, or external read-only agent stores.
/// Key values are NEVER logged or serialized into snapshots.
pub fn resolve_key_value_with_scope(
    slot: &str,
    scope: Option<&crate::types::EnvScope>,
) -> Option<String> {
    if slot.starts_with("kc:") {
        return resolve_keychain_secret(slot);
    }
    if let Some(rest) = slot.strip_prefix("store:") {
        let (source, name) = rest.split_once('|')?;
        let home = dirs::home_dir()?;
        return crate::stores::resolve_store_value(&home, source, name);
    }
    if let Some(rest) = slot.strip_prefix("fnox_proj:") {
        let (proj_hash, env_name) = rest.split_once('|')?;
        let s = scope.filter(|sc| sc.trusted && sc.project_hash.as_deref() == Some(proj_hash))?;
        return resolve_fnox_value_scoped(env_name, Some(s));
    }
    if let Some(rest) = slot.strip_prefix("env_proj:") {
        let (proj_hash, env_name) = rest.split_once('|')?;
        let s = scope.filter(|sc| sc.trusted && sc.project_hash.as_deref() == Some(proj_hash))?;
        let mut candidates: Vec<PathBuf> = s.extra_env_files.iter().map(PathBuf::from).collect();
        if let Some(ref cwd) = s.cwd {
            let p = PathBuf::from(cwd);
            candidates.push(p.join(".env"));
            candidates.push(p.join(".lingonberry").join("env"));
        }
        for file in candidates {
            if let Some(val) = read_env_var_from_file(&file, env_name) {
                return Some(val);
            }
        }
        return None;
    }

    if let Some(s) = scope.filter(|sc| sc.trusted) {
        let mut candidates: Vec<PathBuf> = s.extra_env_files.iter().map(PathBuf::from).collect();
        if let Some(ref cwd) = s.cwd {
            let p = PathBuf::from(cwd);
            candidates.push(p.join(".env"));
            candidates.push(p.join(".lingonberry").join("env"));
        }
        for file in candidates {
            if let Some(val) = read_env_var_from_file(&file, slot) {
                return Some(val);
            }
        }
        if let Some(val) = resolve_fnox_value_scoped(slot, Some(s)) {
            return Some(val);
        }
    }

    if let Ok(val) = std::env::var(slot) {
        if !val.trim().is_empty() {
            return Some(val);
        }
    }
    let home = dirs::home_dir()?;
    for file in env_files(&home) {
        if let Some(val) = read_env_var_from_file(&file, slot) {
            return Some(val);
        }
    }
    resolve_fnox_value_scoped(slot, None)
}

pub fn resolve_key_value(slot: &str) -> Option<String> {
    resolve_key_value_with_scope(slot, None)
}

fn looks_secret(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    ["KEY", "TOKEN", "SECRET", "PASSWORD"].iter().any(|h| upper.contains(h)) || upper.starts_with("NIM")
}

fn parse_env_line(raw: &str) -> Option<(&str, &str)> {
    let line = raw.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let (k, v) = line.split_once('=')?;
    let name = k.trim().strip_prefix("export ").unwrap_or(k.trim()).trim();
    Some((name, v.trim().trim_matches('"').trim_matches('\'')))
}

fn redact_env_text(out: &mut String, content: &str) {
    for (name, val) in content.lines().filter_map(parse_env_line) {
        if val.len() >= 8 && looks_secret(name) && out.contains(val) {
            *out = out.replace(val, &format!("[REDACTED:{name}]"));
        }
    }
}

// Retain rotated tokens too: in-flight workers can still emit an earlier credential.
static ROUTER_TOKENS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

pub(crate) fn register_router_token(token: &str) {
    if token.is_empty() { return; }
    let mut tokens = ROUTER_TOKENS.lock().unwrap();
    if !tokens.iter().any(|known| known == token) {
        tokens.push(token.to_string());
    }
}

pub fn redact_secrets(text: &str) -> String {
    let mut out = text.to_string();
    // Longest first avoids leaking a suffix when tokens share a prefix.
    let mut tokens = ROUTER_TOKENS.lock().unwrap().clone();
    tokens.sort_by_key(|token| std::cmp::Reverse(token.len()));
    for token in tokens {
        out = out.replace(&token, "[REDACTED:router_token]");
    }
    for (k, v) in std::env::vars() {
        if v.len() >= 8 && looks_secret(&k) && out.contains(&v) {
            out = out.replace(&v, &format!("[REDACTED:{k}]"));
        }
    }
    if let Some(home) = dirs::home_dir() {
        for content in env_files(&home).iter().filter_map(|f| fs::read_to_string(f).ok()) {
            redact_env_text(&mut out, &content);
        }
    }
    for (name, val) in FNOX_RESOLVED.lock().unwrap().iter() {
        if val.len() >= 8 {
            out = out.replace(val.as_str(), &format!("[REDACTED:{name}]"));
        }
    }
    for meta in load_keychain_index() {
        if let Some(secret) = resolve_keychain_secret(&meta.slot) {
            if secret.len() >= 8 && out.contains(&secret) {
                out = out.replace(&secret, &format!("[REDACTED:{}]", meta.slot));
            }
        }
    }
    // Redact literal embedded secrets that look like API keys / tokens,
    // even when glued to other text (e.g. NIM_1=nvapi-...).
    let secret_prefixes = ["nvapi-", "sk-", "pk-", "ghp_"];
    let mut redacted = String::with_capacity(out.len());
    let mut current_word: Vec<char> = Vec::new();
    let chars: Vec<char> = out.chars().collect();
    let mut pos = 0;
    while pos < chars.len() {
        let c = chars[pos];
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
            current_word.push(c);
        } else {
            if !current_word.is_empty() {
                let word: String = current_word.iter().collect();
                if word.len() >= 16 && secret_prefixes.iter().any(|p| word.contains(p)) {
                    redacted.push_str("[REDACTED:embedded_secret]");
                } else {
                    redacted.push_str(&word);
                }
                current_word.clear();
            }
            redacted.push(c);
        }
        pos += 1;
    }
    if !current_word.is_empty() {
        let word: String = current_word.iter().collect();
        if word.len() >= 16 && secret_prefixes.iter().any(|p| word.contains(p)) {
            redacted.push_str("[REDACTED:embedded_secret]");
        } else {
            redacted.push_str(&word);
        }
    }
    redacted
}

pub fn scan_discovery() -> DiscoveryData {
    scan_discovery_with_scope(None)
}

pub fn scan_discovery_with_scope(scope: Option<&crate::types::EnvScope>) -> DiscoveryData {
    let mut agents = Vec::new();
    for bin in AGENT_BINS {
        if let Ok(path) = which::which(bin) {
            let canonical_id = if *bin == "pi-rust" { "pi" } else { *bin };
            if !agents.iter().any(|a: &Agent| a.id == canonical_id) {
                agents.push(Agent {
                    id: canonical_id.to_string(),
                    path: Some(path.to_string_lossy().into_owned()),
                });
            }
        }
    }

    let mut keys: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut take = |name: &str, keys: &mut BTreeMap<String, Vec<String>>| {
        if let Some(prov) = provider_for_env(name) {
            if seen.insert(name.to_string()) {
                keys.entry(prov).or_default().push(name.to_string());
            }
        }
    };
    if let Some(home) = dirs::home_dir() {
        for file in env_files(&home) {
            if let Ok(content) = fs::read_to_string(file) {
                for raw in content.lines() {
                    let line = raw.trim();
                    if line.is_empty() || line.starts_with('#') {
                        continue;
                    }
                    if let Some((k, v)) = line.split_once('=') {
                        if v.trim().is_empty() {
                            continue;
                        }
                        let name = k.trim().strip_prefix("export ").unwrap_or(k.trim()).trim();
                        take(name, &mut keys);
                    }
                }
            }
        }
    }
    for (name, val) in std::env::vars() {
        if !val.trim().is_empty() {
            take(&name, &mut keys);
        }
    }

    for name in fnox_output_scoped(&["--no-color", "list"], None)
        .iter()
        .flat_map(|t| parse_fnox_list(t))
    {
        take(&name, &mut keys);
    }

    if let Some(s) = scope.filter(|sc| sc.trusted) {
        let proj_hash = s.project_hash.as_deref().unwrap_or("local");
        let scoped_env_names = crate::env_scope::scan_scoped_env_key_names(s);
        for (prov, names) in scoped_env_names {
            for name in names {
                let slot = format!("env_proj:{proj_hash}|{name}");
                let list = keys.entry(prov.clone()).or_default();
                if !list.contains(&slot) {
                    list.push(slot);
                }
            }
        }
        if let Some(table) = fnox_output_scoped(&["--no-color", "list"], Some(s)) {
            for name in parse_fnox_list(&table) {
                if let Some(prov) = provider_for_env(&name) {
                    let slot = format!("fnox_proj:{proj_hash}|{name}");
                    let list = keys.entry(prov).or_default();
                    if !list.contains(&slot) {
                        list.push(slot);
                    }
                }
            }
        }
    }

    // macOS Keychain-managed slots (non-secret index only)
    let keychain_slots = load_keychain_index();
    for kc in &keychain_slots {
        let list = keys.entry(kc.provider.clone()).or_default();
        if !list.contains(&kc.slot) {
            list.push(kc.slot.clone());
        }
    }

    // Keys from other agents' stores become dispatchable read-only as `store:<file>|<name>` slots.
    let store_keys = dirs::home_dir()
        .map(|h| crate::stores::scan_stores(&h))
        .unwrap_or_default();
    for sk in &store_keys {
        if sk.source == ".env" || sk.source == ".config/lingonberry/env" {
            continue;
        }
        // Skip our own proxy entries inside ~/.pi/agent/
        if sk.source.starts_with(".pi/agent/") && sk.name.contains("lingonberry") {
            continue;
        }
        if known_provider(&sk.provider).is_none() {
            continue;
        }
        let slot = format!("store:{}|{}", sk.source, sk.name);
        let list = keys.entry(sk.provider.clone()).or_default();
        if !list.contains(&slot) {
            list.push(slot);
        }
    }

    for list in keys.values_mut() {
        list.sort();
    }

    let mut providers = BTreeMap::new();
    for prov in keys.keys() {
        if let Some(kc) = keychain_slots
            .iter()
            .find(|m| m.provider == *prov && m.base_url.is_some())
        {
            providers.insert(
                prov.clone(),
                Provider {
                    id: prov.clone(),
                    base_url: kc.base_url.clone().unwrap_or_default(),
                    style: Some("openai-completions".into()),
                },
            );
        } else if let Some((url, style, _)) = known_provider(prov) {
            providers.insert(
                prov.clone(),
                Provider {
                    id: prov.clone(),
                    base_url: url.to_string(),
                    style: style.map(str::to_string),
                },
            );
        } else {
            providers.insert(
                prov.clone(),
                Provider {
                    id: prov.clone(),
                    base_url: String::new(),
                    style: None,
                },
            );
        }
    }

    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    let _ = ensure_mini_harness();
    let mut library_dirs: Vec<String> = [
        home.join(".claude").join("skills"),
        home.join(".agent-skills"),
        home.join(".agents").join("skills"),
        home.join(".codex").join("skills"),
        home.join(".config").join("opencode").join("skills"),
    ]
    .into_iter()
    .filter(|p| p.exists())
    .map(|p| p.to_string_lossy().into_owned())
    .collect();
    let mini_dir = mini_harness_skills_dir();
    if mini_dir.exists() {
        let s = mini_dir.to_string_lossy().into_owned();
        if !library_dirs.contains(&s) {
            library_dirs.push(s);
        }
    }

    let mut ssh_hosts = Vec::new();
    if let Ok(ssh_cfg) = fs::read_to_string(home.join(".ssh").join("config")) {
        for raw in ssh_cfg.lines() {
            let trimmed = raw.trim();
            if let Some(rest) = trimmed.strip_prefix("Host ") {
                for host in rest.split_whitespace() {
                    if !host.contains('*') && !host.contains('?') && !host.contains('!') {
                        ssh_hosts.push(host.to_string());
                    }
                }
            }
        }
    }

    let mut git_projects = Vec::new();
    for root in project_roots(&home) {
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.join(".git").exists() {
                    git_projects.push(p.to_string_lossy().into_owned());
                }
            }
        }
    }

    DiscoveryData {
        agents,
        keys,
        providers,
        library_dirs,
        ssh_hosts,
        git_projects,
        browsers: Vec::new(),
        stores: store_keys,
        keychain_slots,
    }
}

/// The core is often started by launchd or Finder, which gives a minimal PATH that hides
/// the agent CLIs installed under the user's tool directories. Add the usual ones once at startup.
pub fn ensure_tool_path() {
    let home = std::env::var("HOME").unwrap_or_default();
    let mut parts: Vec<String> = std::env::var("PATH")
        .unwrap_or_default()
        .split(':')
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    let extra = [
        format!("{home}/.local/bin"),
        format!("{home}/.cargo/bin"),
        format!("{home}/.npm-global/bin"),
        format!("{home}/.bun/bin"),
        "/opt/homebrew/bin".to_string(),
        "/opt/homebrew/sbin".to_string(),
        "/usr/local/bin".to_string(),
    ];
    for dir in extra {
        if !parts.contains(&dir) {
            parts.push(dir);
        }
    }
    std::env::set_var("PATH", parts.join(":"));
}

/// The provider worker and its key pool share the same configured/default model.
pub fn provider_default_model<'a>(d: &'a DiscoveryData, provider: &str) -> Option<&'a str> {
    d.keychain_slots.iter()
        .find(|m| m.provider == provider && m.model.is_some())
        .and_then(|m| m.model.as_deref())
        .or_else(|| known_provider(provider).and_then(|(_, _, m)| m))
}

pub fn build_workers(d: &DiscoveryData) -> Vec<DiscoveredWorker> {
    let mut out = Vec::new();
    let cfg_tiers = load_config().map(|c| c.key_tiers).unwrap_or_default();

    // `pi` workers: one per provider with available key slots. Keys stay in Keychain / env
    // and are injected dynamically via Lingonberry's local proxy or LeaseGuard.
    for (prov, keys) in &d.keys {
        if keys.is_empty() {
            continue;
        }
        let default_model = provider_default_model(d, prov).map(str::to_string);
        let pi_agent = d.agents.iter().find(|a| a.id == "pi");
        let tier = cfg_tiers
            .get(prov)
            .map(|s| KeyCostTier::from_str(s))
            .or_else(|| {
                d.keychain_slots
                    .iter()
                    .find(|m| m.provider == *prov)
                    .map(|m| KeyCostTier::from_str(&m.cost_tier))
            })
            .unwrap_or_else(|| infer_cost_tier(prov, None));
        let tier = model_cost_tier(prov, default_model.as_deref(), tier);
        let caps = crate::capabilities::probe_model_capabilities(
            default_model.as_deref(),
            prov,
            "pi",
        );
        out.push(DiscoveredWorker {
            id: format!("pi:{prov}"),
            agent: "pi".to_string(),
            key_name: None,
            provider: prov.clone(),
            base_url: d
                .providers
                .get(prov)
                .map(|p| p.base_url.clone())
                .filter(|u| !u.is_empty())
                .or_else(|| known_provider(prov).map(|(url, _, _)| url.to_string())),
            model: default_model,
            write_access: true,
            path: pi_agent.and_then(|a| a.path.clone()),
            cost_tier: tier,
            is_remote: false,
            ssh_host: None,
            tunnel_port: None,
            capabilities: caps,
        });
    }

    // CLI agent workers (each uses its own local login/OAuth, never Lingonberry owner keys)
    for agent in &d.agents {
        if agent.id == "pi" || agent.id == "nim-chat" {
            continue;
        }
        let caps = crate::capabilities::probe_model_capabilities(None, &agent.id, &agent.id);
        out.push(DiscoveredWorker {
            id: agent.id.clone(),
            agent: agent.id.clone(),
            key_name: None,
            provider: agent.id.clone(),
            base_url: None,
            model: None,
            write_access: WRITE_AGENTS.contains(&agent.id.as_str()),
            path: agent.path.clone(),
            cost_tier: KeyCostTier::Local,
            is_remote: false,
            ssh_host: None,
            tunnel_port: None,
            capabilities: caps,
        });
    }

    out
}

/// Workers for owner-defined agents (`config.custom_agents`). Returns `(pin_only, worker)` pairs; an
/// agent whose executable cannot be found is skipped so a typo never makes a phantom worker.
pub fn build_custom_workers(custom: &[crate::config::CustomAgent]) -> Vec<(bool, DiscoveredWorker)> {
    let mut out = Vec::new();
    for ca in custom {
        let id = ca.id.trim();
        if id.is_empty() || ca.bin.trim().is_empty() {
            continue;
        }
        let path = if std::path::Path::new(&ca.bin).is_absolute() {
            std::path::Path::new(&ca.bin).exists().then(|| ca.bin.clone())
        } else {
            which::which(&ca.bin).ok().map(|p| p.to_string_lossy().into_owned())
        };
        let Some(path) = path else { continue };
        let tier = ca.cost_tier.as_deref().map(KeyCostTier::from_str).unwrap_or(KeyCostTier::Local);
        out.push((
            ca.pin_only,
            DiscoveredWorker {
                id: id.to_string(),
                agent: id.to_string(),
                key_name: None,
                provider: id.to_string(),
                base_url: None,
                model: None,
                write_access: ca.write_access,
                path: Some(path),
                cost_tier: tier,
                is_remote: false,
                ssh_host: None,
                tunnel_port: None,
                capabilities: crate::capabilities::probe_model_capabilities(None, id, id),
            },
        ));
    }
    out
}

/// Expands a custom agent's argument templates. `{prompt}`, `{model}` and `{cwd}` are substituted in
/// every template argument; if no template mentions `{prompt}` the prompt is appended as the last
/// argument, so a bare `["--yes"]` definition still receives its task.
pub fn custom_agent_args(
    ca: &crate::config::CustomAgent,
    model: Option<&str>,
    cwd: &Path,
    read_only: bool,
    prompt: &str,
) -> Vec<String> {
    let model = model.map(str::trim).filter(|m| !m.is_empty());
    let cwd = cwd.to_string_lossy();
    let expand = |t: &String| -> String {
        t.replace("{prompt}", prompt)
            .replace("{model}", model.unwrap_or(""))
            .replace("{cwd}", &cwd)
    };
    let mut args: Vec<String> = ca.args.iter().map(&expand).collect();
    if model.is_some() {
        args.extend(ca.model_args.iter().map(&expand));
    }
    if read_only {
        args.extend(ca.read_only_args.iter().map(&expand));
    }
    let mentions_prompt = ca.args.iter().chain(&ca.model_args).chain(&ca.read_only_args)
        .any(|t| t.contains("{prompt}"));
    if !mentions_prompt {
        args.push(prompt.to_string());
    }
    args
}

/// Models offered to `pi` and `/v1/models` per provider: the configured default, plus known pool models.
/// Pi speaks the native Gemini API to a provider literally named "google", which the
/// OpenAI-compatible proxy cannot serve, so register it with Pi under an alias.
pub fn pi_provider_name(provider: &str) -> &str {
    if provider == "google" { "lb-google" } else { provider }
}

/// Pi sends only a bare model id: find the keyed provider that lists it.
pub fn provider_for_model<'a>(mut keyed: impl Iterator<Item = &'a String>, model: &str) -> Option<String> {
    keyed
        .find(|p| {
            known_provider(p)
                .and_then(|(_, _, m)| m)
                .is_some_and(|m| provider_models(p, m).iter().any(|id| id == model))
        })
        .cloned()
}

pub fn provider_models(provider: &str, default_model: &str) -> Vec<String> {
    let mut models = vec![default_model.to_string()];
    let extras: &[&str] = match provider {
        "nim" => &[
            "nvidia/nemotron-3-ultra-550b-a55b",
            "nvidia/nemotron-3.5-bolt-e4b",
            "nvidia/nemotron-3.5-super-vl-120b-a12b",
            "nvidia/nemotron-3.5-lightning-30b-a3b",
            "nvidia/nemotron-3-nano-omni-30b-a3b-reasoning",
        ],
        "openrouter" => &[
            "openrouter/free",
            "nvidia/nemotron-3-ultra-550b-a55b:free",
            "google/gemma-4-31b-it:free",
        ],
        "google" => &[
            "gemini-2.5-flash",
            "gemini-2.5-pro",
        ],
        "deepseek" => &[
            "deepseek-chat",
            "deepseek-reasoner",
        ],
        "groq" => &[
            "llama-3.3-70b-versatile",
            "llama-3.1-8b-instant",
            "openai/gpt-oss-120b",
            "openai/gpt-oss-20b",
        ],
        _ => &[],
    };
    for m in extras {
        if *m != default_model && !models.iter().any(|existing| existing == m) {
            models.push((*m).to_string());
        }
    }
    models
}

/// Checks whether a requested model id is compatible with a given provider.
pub fn provider_supports_model(provider: &str, model: &str, discovery: &DiscoveryData) -> bool {
    let prov = provider.trim();
    let m = model.trim();
    if m.is_empty() {
        return true;
    }
    if prov == "openrouter" {
        // Free models only: a paid id on this key would bill the owner.
        return model_cost_tier(prov, Some(m), KeyCostTier::MeteredPaid) == KeyCostTier::FreeTier;
    }
    if let Some((_, _, def_m)) = known_provider(prov) {
        if def_m.is_some_and(|dm| provider_models(prov, dm).iter().any(|id| id == m)) {
            return true;
        }
    }
    if discovery
        .keychain_slots
        .iter()
        .any(|s| s.provider == prov && s.model.as_deref() == Some(m))
    {
        return true;
    }
    match prov {
        "google" => m.starts_with("gemini-"),
        "deepseek" => m.starts_with("deepseek-"),
        "nim" => m.starts_with("nvidia/") || m.starts_with("meta/") || m.starts_with("mistralai/"),
        "groq" => {
            m.starts_with("llama-")
                || m.starts_with("openai/gpt-oss-")
                || m.starts_with("mixtral-")
                || m.starts_with("gemma2-")
        }
        "openai" => m.starts_with("gpt-") || m.starts_with("o1") || m.starts_with("o3") || m.starts_with("o4"),
        "anthropic" => m.starts_with("claude-"),
        _ => true,
    }
}

/// Custom router homes own their pi config; the default home keeps pi's usual location.
pub fn pi_agent_dir(_home: &Path) -> PathBuf {
    // Router workers must never share writable auth/models with standalone Pi,
    // including the default ~/.lingonberry layout. Existing owner state stays put.
    crate::config::lingonberry_home().join("pi/agent")
}

/// Configure pi with the loopback proxy token, never raw provider keys.
pub fn configure_pi_rust(home: &Path, disc: &DiscoveryData) -> Result<(), Box<dyn std::error::Error>> {
    let pi_agent_dir = pi_agent_dir(home);
    std::fs::create_dir_all(pi_agent_dir.join("sessions"))?;
    // pi writes docs/codemode.md at startup; the sandbox allows exactly that file.
    std::fs::create_dir_all(pi_agent_dir.join("docs"))?;

    let cfg = load_config().unwrap_or_default();
    let local_token = ensure_proxy_token()?;
    let proxy_base = format!("http://127.0.0.1:{}/v1", cfg.port);

    let mut auth: serde_json::Map<String, serde_json::Value> = serde_json::Map::new();
    let mut providers: serde_json::Map<String, serde_json::Value> = serde_json::Map::new();

    for (prov, keys) in &disc.keys {
        if keys.is_empty() {
            continue;
        }
        let default_model = disc
            .keychain_slots
            .iter()
            .find(|m| m.provider == *prov && m.model.is_some())
            .and_then(|m| m.model.clone())
            .or_else(|| known_provider(prov).and_then(|(_, _, m)| m.map(str::to_string)));
        let Some(model_id) = default_model else {
            continue;
        };

        auth.insert(
            pi_provider_name(prov).to_string(),
            serde_json::json!({
                "type": "api_key",
                "key": local_token,
            }),
        );
        providers.insert(
            pi_provider_name(prov).to_string(),
            serde_json::json!({
                "baseUrl": proxy_base,
                "api": "openai-completions",
                "apiKey": local_token,
                "models": provider_models(prov, &model_id)
                    .iter()
                    .map(|id| serde_json::json!({"id": id, "name": id}))
                    .collect::<Vec<_>>(),
            }),
        );
    }

    let auth_path = pi_agent_dir.join("auth.json");
    let models_path = pi_agent_dir.join("models.json");
    crate::config::write_private_file(&auth_path, &serde_json::to_string_pretty(&serde_json::Value::Object(auth))?)?;
    crate::config::write_private_file(
        &models_path,
        &serde_json::to_string_pretty(&serde_json::json!({
            "providers": serde_json::Value::Object(providers)
        }))?,
    )?;
    Ok(())
}

/// Tests an API key against `{base_url}/models` and returns discovered model IDs (truncated).
pub async fn probe_provider_models(
    base_url: &str,
    api_key: &str,
) -> anyhow::Result<Vec<String>> {
    let endpoint = format!("{}/models", base_url.trim_end_matches('/'));
    let client = crate::agents::shared_http_client();
    let resp = client
        .get(&endpoint)
        .timeout(std::time::Duration::from_secs(12))
        .bearer_auth(api_key)
        .send()
        .await?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        anyhow::bail!(
            "HTTP {}: {}",
            status.as_u16(),
            redact_secrets(&body.chars().take(200).collect::<String>())
        );
    }
    let json: serde_json::Value = resp.json().await?;
    let models = json["data"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item["id"].as_str().map(str::to_string))
                .take(25)
                .collect()
        })
        .unwrap_or_default();
    Ok(models)
}

/// Determines the safest consented command to install `pi` (`pi_agent_rust`) on this host.
pub fn recommended_pi_install_cmd() -> Option<(&'static str, Vec<&'static str>)> {
    if which::which("cargo").is_ok() {
        Some((
            "cargo",
            vec![
                "install",
                "--git",
                "https://github.com/Dicklesworthstone/pi_agent_rust",
                "--locked",
            ],
        ))
    } else if which::which("brew").is_ok() {
        Some(("brew", vec!["install", "pi-coding-agent"]))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openrouter_model_compatibility_includes_free_router() {
        let disc = DiscoveryData { agents: vec![], keys: BTreeMap::new(), providers: BTreeMap::new(),
            library_dirs: vec![], ssh_hosts: vec![], git_projects: vec![], browsers: vec![],
            stores: vec![], keychain_slots: vec![] };
        assert!(provider_supports_model("openrouter", "openrouter/free", &disc));
        assert!(provider_supports_model("openrouter", "vendor/model:free", &disc));
        assert!(!provider_supports_model("openrouter", "vendor/model", &disc));
    }

    #[test]
    fn provider_mapping_covers_named_and_generic_keys() {
        assert_eq!(provider_for_env("NIM_1").as_deref(), Some("nim"));
        assert_eq!(provider_for_env("NVIDIA_API_KEY").as_deref(), Some("nim"));
        assert_eq!(provider_for_env("GOOGLE_STUDIO_API").as_deref(), Some("google"));
        assert_eq!(provider_for_env("GEMINI_API_KEY").as_deref(), Some("google"));
        assert_eq!(provider_for_env("GROQ_API_KEY").as_deref(), Some("groq"));
        assert_eq!(provider_for_env("OPENROUTER_API_KEY").as_deref(), Some("openrouter"));
        assert_eq!(provider_for_env("XAI_API_KEY").as_deref(), Some("xai"));
        assert_eq!(provider_for_env("MOONSHOT_API_KEY").as_deref(), Some("kimi"));
        assert_eq!(provider_for_env("QWEN_API_KEY").as_deref(), Some("qwen"));
        assert_eq!(provider_for_env("FOO_API_KEY").as_deref(), Some("foo"));
        assert_eq!(provider_for_env("NIMBUS_TOKEN"), None);
        assert_eq!(provider_for_env("PATH"), None);
    }

    #[test]
    fn fnox_table_yields_names_only() {
        let table = " Key            Type                 Provider Key  Description \n NIM_1          provider (keychain)  NIM_1 \n GROQ_API_KEY   provider (keychain)  GROQ_API_KEY \n";
        assert_eq!(super::parse_fnox_list(table), vec!["NIM_1", "GROQ_API_KEY"]);
        assert!(!super::is_env_name("--help"));
    }

    #[test]
    fn env_file_keys_are_redacted() {
        let file = "# c\nexport NIM_9=\"nvapi-FILE-ONLY-VALUE\"\nPLAIN_NAME=keep-this-value\n";
        let mut out = "a nvapi-FILE-ONLY-VALUE b keep-this-value".to_string();
        super::redact_env_text(&mut out, file);
        assert_eq!(out, "a [REDACTED:NIM_9] b keep-this-value");
    }

    #[test]
    fn bare_pi_models_resolve_to_their_provider() {
        let keyed: Vec<String> = ["nim", "groq", "google"].iter().map(|s| s.to_string()).collect();
        let find = |m| super::provider_for_model(keyed.iter(), m);
        assert_eq!(find("openai/gpt-oss-120b").as_deref(), Some("groq"));
        assert_eq!(find("gemini-2.5-flash").as_deref(), Some("google"));
        assert_eq!(find("nvidia/nemotron-3.5-bolt-e4b").as_deref(), Some("nim"));
        assert_eq!(find("unknown-model"), None);
        assert_eq!(super::pi_provider_name("google"), "lb-google");
    }

    #[test]
    fn configure_pi_rust_never_writes_raw_provider_secrets() {
        let _env = crate::HOME_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("lbr-pi-cfg-{}", uuid::Uuid::new_v4()));
        let lb_dir = dir.join(".lingonberry");
        fs::create_dir_all(&lb_dir).unwrap();
        std::env::set_var("LINGONBERRY_HOME", &lb_dir);
        std::env::set_var("NIM_1", "nvapi-SUPER-SECRET-SHOULD-NOT-LEAK");

        let mut keys = BTreeMap::new();
        keys.insert("nim".into(), vec!["NIM_1".into()]);
        let disc = DiscoveryData {
            agents: vec![],
            keys,
            providers: BTreeMap::new(),
            library_dirs: vec![],
            ssh_hosts: vec![],
            git_projects: vec![],
            browsers: vec![],
            stores: vec![],
            keychain_slots: vec![],
        };
        configure_pi_rust(&dir, &disc).unwrap();
        let auth_text = fs::read_to_string(lb_dir.join("pi/agent/auth.json")).unwrap();
        let models_text = fs::read_to_string(lb_dir.join("pi/agent/models.json")).unwrap();
        assert!(!auth_text.contains("nvapi-SUPER-SECRET"));
        assert!(!models_text.contains("nvapi-SUPER-SECRET"));
        assert!(models_text.contains("127.0.0.1:8799/v1"));
        assert!(models_text.contains("\"nim\""));

        std::env::remove_var("LINGONBERRY_HOME");
        std::env::remove_var("NIM_1");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn scoped_project_keys_do_not_leak_across_projects_or_untrusted_dirs() {
        let dir_a = std::env::temp_dir().join(format!("lbr-proj-a-{}", uuid::Uuid::new_v4()));
        let dir_b = std::env::temp_dir().join(format!("lbr-proj-b-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir_a).unwrap();
        fs::create_dir_all(&dir_b).unwrap();
        fs::write(dir_a.join(".env"), "NIM_1=\"nvapi-PROJECT-A-SECRET\"\n").unwrap();
        fs::write(dir_b.join(".env"), "NIM_1=\"nvapi-PROJECT-B-SECRET\"\n").unwrap();

        let hash_a = crate::env_scope::project_hash_for_path(&dir_a);
        let hash_b = crate::env_scope::project_hash_for_path(&dir_b);
        assert_ne!(hash_a, hash_b);

        let scope_a_trusted = crate::types::EnvScope {
            cwd: Some(dir_a.to_string_lossy().into_owned()),
            project_hash: Some(hash_a.clone()),
            trusted: true,
            fnox_config_path: None,
            fnox_profiles: vec![],
            extra_env_files: vec![],
            fnox_non_interactive: true,
        };
        let scope_a_untrusted = crate::types::EnvScope {
            trusted: false,
            ..scope_a_trusted.clone()
        };

        let slot_a = format!("env_proj:{hash_a}|NIM_1");
        let slot_b = format!("env_proj:{hash_b}|NIM_1");
        assert_eq!(
            resolve_key_value_with_scope(&slot_a, Some(&scope_a_trusted)).as_deref(),
            Some("nvapi-PROJECT-A-SECRET")
        );
        // Untrusted directory never reads project secret
        assert_eq!(resolve_key_value_with_scope(&slot_a, Some(&scope_a_untrusted)), None);
        // Project A scope cannot access Project B's secret slot
        assert_eq!(resolve_key_value_with_scope(&slot_b, Some(&scope_a_trusted)), None);

        let _ = fs::remove_dir_all(&dir_a);
        let _ = fs::remove_dir_all(&dir_b);
    }
}

#[cfg(test)]
mod tcc_tests {
    use super::*;

    #[test]
    fn default_roots_exclude_tcc_protected_dirs() {
        let home = PathBuf::from("/Users/x");
        let mut all = project_roots(&home);
        all.extend(env_files(&home));
        all.extend(crate::stores::store_paths(&home));
        for r in &all {
            for p in TCC_PROTECTED_DIRS {
                assert!(!r.starts_with(home.join(p)), "{} is TCC-protected", r.display());
            }
        }
    }
}
