//! Self-contained built-in mini-harness, host readiness diagnosis, git worktree isolation,
//! and real evidence gate execution.

use crate::config::lingonberry_home;
use crate::discovery::redact_secrets;
use crate::types::{DiscoveryData, KeyCostTier, ReadinessReport};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct BuiltinSkill {
    pub id: &'static str,
    pub title: &'static str,
    pub body: &'static str,
}

pub const MINI_HARNESS_SKILLS: &[BuiltinSkill] = &[
    BuiltinSkill {
        id: "systematic-debugging",
        title: "Systematic Root-Cause Debugging",
        body: "1. Reproduce the failure with exact command/inputs.\n2. Inspect stack/stderr/state before patching.\n3. Propose minimal root-cause fix and verify with a test or build gate.",
    },
    BuiltinSkill {
        id: "architecture-first-build",
        title: "Architecture-First Modular Build",
        body: "1. Check existing interfaces and boundaries before editing.\n2. Keep edits cohesive and modular.\n3. Verify compilation, types, and unit tests before reporting completion.",
    },
    BuiltinSkill {
        id: "secure-review-constitution",
        title: "Security & Secret-Boundary Review",
        body: "1. Check auth boundaries, input validation, path confinement, and secret redaction.\n2. Verify no keys or credentials appear in logs, payloads, or disk configs.\n3. Prefer read-only inspection first; cite exact lines/checks.",
    },
    BuiltinSkill {
        id: "deep-retrieval-brief",
        title: "Source-Grounded Research & Planning",
        body: "1. Cite concrete files/observations only; state unknowns honestly.\n2. Break multi-part prompts into clear non-overlapping subtasks with verification gates.",
    },
];

pub fn mini_harness_skills_dir() -> PathBuf {
    lingonberry_home().join("harness").join("skills")
}

/// Ensures ~/.lingonberry/harness/skills contains the built-in mini-harness so machines without
/// external ~/.agent-skills still get real structured skills, hooks, and verification rules.
pub fn ensure_mini_harness() -> bool {
    let base = mini_harness_skills_dir();
    if fs::create_dir_all(&base).is_err() {
        return false;
    }
    for skill in MINI_HARNESS_SKILLS {
        let dir = base.join(skill.id);
        if fs::create_dir_all(&dir).is_err() {
            return false;
        }
        let file = dir.join("SKILL.md");
        if !file.exists() {
            let content = format!(
                "---\nname: {}\ndescription: {}\n---\n\n{}\n",
                skill.id, skill.title, skill.body
            );
            if fs::write(&file, content).is_err() {
                return false;
            }
        }
    }
    true
}

pub fn infer_cost_tier(provider: &str, _slot: Option<&str>) -> KeyCostTier {
    match provider.trim().to_ascii_lowercase().as_str() {
        "ollama" | "llamacpp" | "llama_cpp" | "local" | "mlx" => KeyCostTier::Local,
        "nim" | "groq" | "google" | "cerebras" | "kilo" | "opencode" => KeyCostTier::FreeTier,
        _ => KeyCostTier::MeteredPaid,
    }
}

/// OpenRouter billing follows the actual model, never a provider/key/catalog override.
/// Missing model IDs fail closed. Other providers preserve their resolved tier.
pub fn model_cost_tier(provider: &str, model: Option<&str>, fallback: KeyCostTier) -> KeyCostTier {
    if provider == "openrouter" {
        match model {
            Some(m) if m.ends_with(":free") || m == "openrouter/free" => KeyCostTier::FreeTier,
            _ => KeyCostTier::MeteredPaid,
        }
    } else {
        fallback
    }
}

pub fn detect_mcp_configured_agents() -> Vec<String> {
    let mut configured = Vec::new();
    let Some(home) = dirs::home_dir() else {
        return configured;
    };
    let checks: &[(&str, PathBuf, &[&str])] = &[
        ("claude", home.join(".claude.json"), &["lingonberry-router", "lingonberry_router"]),
        ("codex", home.join(".codex").join("config.toml"), &["lingonberry_router", "lingonberry-router"]),
        ("opencode", home.join(".config").join("opencode").join("opencode.json"), &["lingonberry-router", "lingonberry_router"]),
    ];
    for (name, path, markers) in checks {
        if let Ok(content) = fs::read_to_string(path) {
            if markers.iter().any(|m| content.contains(m)) {
                configured.push((*name).to_string());
            }
        }
    }
    configured
}

pub fn build_readiness_report(
    disc: &DiscoveryData,
    key_tiers: &std::collections::BTreeMap<String, String>,
) -> ReadinessReport {
    build_readiness_report_inner(disc, key_tiers, 0, 0, 0)
}

pub fn build_readiness_report_with_store(
    disc: &DiscoveryData,
    cfg: &crate::config::Config,
    store: &crate::storage::SqliteStore,
) -> ReadinessReport {
    let indexed_skills = store.count_skills();
    let trusted_workspaces = store.list_trusted_workspaces().len();
    let prompt_templates = crate::library::list_prompts(cfg, None, None, None).len();
    build_readiness_report_inner(
        disc,
        &cfg.key_tiers,
        indexed_skills,
        prompt_templates,
        trusted_workspaces,
    )
}

fn build_readiness_report_inner(
    disc: &DiscoveryData,
    key_tiers: &std::collections::BTreeMap<String, String>,
    indexed_cold_skills_count: usize,
    prompt_templates_count: usize,
    trusted_workspaces_count: usize,
) -> ReadinessReport {
    let pi_agent = disc
        .agents
        .iter()
        .find(|a| a.id == "pi" || a.id == "pi-rust");
    let pi_installed = pi_agent.and_then(|a| a.path.as_ref()).is_some();
    let pi_path = pi_agent.and_then(|a| a.path.clone());
    let mini_harness_ready = mini_harness_skills_dir().exists() || ensure_mini_harness();

    let mut free_keys_count = 0usize;
    let mut paid_keys_count = 0usize;
    for (prov, slots) in &disc.keys {
        for slot in slots {
            let tier = key_tiers
                .get(slot)
                .or_else(|| key_tiers.get(prov))
                .map(|s| KeyCostTier::from_str(s))
                .or_else(|| {
                    disc.keychain_slots
                        .iter()
                        .find(|m| m.slot == *slot)
                        .map(|m| KeyCostTier::from_str(&m.cost_tier))
                })
                .unwrap_or_else(|| infer_cost_tier(prov, Some(slot)));
            let tier = model_cost_tier(prov, crate::discovery::provider_default_model(disc, prov), tier);
            match tier {
                KeyCostTier::Local | KeyCostTier::FreeTier => free_keys_count += 1,
                KeyCostTier::MeteredPaid => paid_keys_count += 1,
            }
        }
    }

    let external_skills_count = indexed_cold_skills_count.max(disc.library_dirs.len());
    let mcp_configured_agents = detect_mcp_configured_agents();
    let has_cli_worker = disc
        .agents
        .iter()
        .any(|a| a.id != "pi" && a.path.is_some());
    let daemon_ok = crate::config::api_token_path().exists() && mini_harness_ready;
    let dispatch_ready = free_keys_count > 0 || has_cli_worker;

    let mut recommendations = Vec::new();
    if !dispatch_ready {
        recommendations.push(
            "No dispatchable free-tier/local keys or local CLI agents found; add a key (NIM/Google/Groq) or install a CLI agent.".into(),
        );
    }
    if !pi_installed {
        recommendations.push(
            "Install `pi` (pi-rust) for fast, low-cost local tool execution via Lingonberry's authenticated proxy.".into(),
        );
    }
    if mcp_configured_agents.is_empty() {
        recommendations.push(
            "Optional: wire 5 lean MCP tools (lb_brief, lb_skill, lb_run, lb_fanout, lb_status) via Setup -> Self-Config or `lingonberry-core self-config --apply`.".into(),
        );
    }
    if indexed_cold_skills_count <= MINI_HARNESS_SKILLS.len() && disc.library_dirs.len() <= 1 {
        recommendations.push(
            "No external skill vaults registered; built-in mini-harness is active. Add cold folders via `skill_vault_paths` for zero-bloat FTS5 search.".into(),
        );
    }
    if free_keys_count == 0 && paid_keys_count > 0 {
        recommendations.push(
            "Only metered paid keys detected; runs require explicit `--approve` until a free-tier/local key is added.".into(),
        );
    }

    let mode = if dispatch_ready && (pi_installed || !mcp_configured_agents.is_empty()) {
        if external_skills_count > MINI_HARNESS_SKILLS.len() {
            "full".to_string()
        } else {
            "mini_harness".to_string()
        }
    } else if dispatch_ready {
        "mini_harness".to_string()
    } else {
        "bare_minimum".to_string()
    };

    ReadinessReport {
        pi_installed,
        pi_path,
        mini_harness_ready,
        agents_count: disc.agents.len(),
        free_keys_count,
        paid_keys_count,
        external_skills_count,
        mode,
        recommendations,
        daemon_ok,
        dispatch_ready,
        indexed_cold_skills_count,
        prompt_templates_count,
        trusted_workspaces_count,
        mcp_configured_agents,
    }
}

/// Finds the git repository root for `cwd`, if `cwd` is inside one.
pub fn git_repo_root(cwd: &Path) -> Option<PathBuf> {
    let out = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(cwd)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let root = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if root.is_empty() {
        None
    } else {
        Some(PathBuf::from(root))
    }
}

// A single deadline covers all Git commands in an apply, including hooks/filters.
/// One lock per base repository, shared by every run in this process.
fn repo_apply_lock(repo_root: &Path) -> std::sync::Arc<std::sync::Mutex<()>> {
    static LOCKS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<PathBuf, std::sync::Arc<std::sync::Mutex<()>>>>> =
        std::sync::OnceLock::new();
    let key = repo_root.canonicalize().unwrap_or_else(|_| repo_root.to_path_buf());
    let mut map = LOCKS.get_or_init(Default::default).lock().unwrap_or_else(|p| p.into_inner());
    map.entry(key).or_default().clone()
}

thread_local! {
    static APPLY_DEADLINE: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

trait WorktreeCommand {
    fn worktree_output(&mut self) -> std::io::Result<std::process::Output>;
}

impl WorktreeCommand for Command {
    fn worktree_output(&mut self) -> std::io::Result<std::process::Output> {
        worktree_output(self, None)
    }
}

fn worktree_output(cmd: &mut Command, input: Option<&[u8]>) -> std::io::Result<std::process::Output> {
    use std::io::{Read, Write};
    use std::process::Stdio;
    let deadline = APPLY_DEADLINE.with(|d| d.get());
    if deadline.is_none() && input.is_none() { return cmd.output(); }
    let deadline = deadline.unwrap_or_else(|| std::time::Instant::now() + std::time::Duration::from_secs(30));
    if std::time::Instant::now() >= deadline {
        return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "apply deadline exceeded"));
    }
    #[cfg(unix)]
    { use std::os::unix::process::CommandExt; cmd.process_group(0); }
    let mut child = cmd.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    // Drain both pipes and write input concurrently: neither a full pipe nor a
    // hook that never reads stdin may prevent deadline enforcement.
    std::thread::scope(|scope| {
        let mut stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let out = scope.spawn(move || { let mut b = Vec::new(); stdout.read_to_end(&mut b).map(|_| b) });
        let err = scope.spawn(move || { let mut b = Vec::new(); stderr.read_to_end(&mut b).map(|_| b) });
        let stdin = child.stdin.take();
        let writer = scope.spawn(move || -> std::io::Result<()> {
            if let (Some(mut pipe), Some(bytes)) = (stdin, input) { pipe.write_all(bytes)?; }
            Ok(())
        });
        let status = loop {
            // Even if Git exited, descendants can still hold its pipes open.
            if std::time::Instant::now() >= deadline {
                #[cfg(unix)]
                { let _ = Command::new("/bin/kill").args(["-KILL", &format!("-{}", child.id())]).status(); }
                let _ = child.kill();
                let _ = child.wait();
                break Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "apply deadline exceeded"));
            }
            match child.try_wait() {
                Ok(Some(status)) if out.is_finished() && err.is_finished() && writer.is_finished() => break Ok(status),
                Ok(_) => std::thread::sleep(std::time::Duration::from_millis(10)),
                Err(e) => { let _ = child.kill(); let _ = child.wait(); break Err(e); }
            }
        };
        let status = status?;
        let join_error = || std::io::Error::other("apply pipe thread panicked");
        writer.join().map_err(|_| join_error())??;
        Ok(std::process::Output {
            status, stdout: out.join().map_err(|_| join_error())??,
            stderr: err.join().map_err(|_| join_error())??,
        })
    })
}

/// True when `needle` appears in `line` not glued to a preceding word character.
fn has_cmd(line: &str, needle: &str) -> bool {
    line.match_indices(needle).any(|(i, _)| {
        line[..i].chars().next_back().map_or(true, |c| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
    })
}

/// Reasons a worktree diff must wait for the owner. Pure so it is testable without git.
/// `name_status` is `git diff --name-status --no-renames` output, `patch` the unified diff,
/// `transcript` the worker output. Empty result means safe to apply.
pub fn assess_apply_risk(name_status: &str, patch: &str, transcript: &str) -> Vec<String> {
    let mut reasons = Vec::new();
    let mut deleted = Vec::new();
    for line in name_status.lines() {
        let mut parts = line.splitn(2, '\t');
        let (status, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or("").trim());
        if path.is_empty() {
            continue;
        }
        if status.starts_with('D') {
            deleted.push(path.to_string());
        }
        let comps: Vec<&str> = path.split('/').collect();
        if path.starts_with('/') || comps.contains(&"..") {
            reasons.push(format!("touches a path outside the target repo: {path}"));
        }
        let name = comps.last().copied().unwrap_or("");
        if name == ".env" || name.starts_with(".env.") || comps.first() == Some(&".git") || name == ".gitmodules" {
            reasons.push(format!("touches a protected file: {path}"));
        } else if comps.first().is_some_and(|c| matches!(*c, ".github" | ".circleci" | ".buildkite"))
            || matches!(name, ".gitlab-ci.yml" | "Jenkinsfile" | "azure-pipelines.yml" | "bitbucket-pipelines.yml")
        {
            reasons.push(format!("touches CI configuration: {path}"));
        }
    }
    if !deleted.is_empty() {
        let shown: Vec<&str> = deleted.iter().take(5).map(String::as_str).collect();
        reasons.push(format!("deletes {} tracked file(s): {}", deleted.len(), shown.join(", ")));
    }
    // Patch scan: destructive SQL added to migrations, symlinks that leave the repo.
    let mut file = String::new();
    let mut symlink = false;
    for line in patch.lines() {
        if let Some(f) = line.strip_prefix("+++ b/") {
            file = f.to_string();
        } else if line.starts_with("diff --git") {
            file.clear();
            symlink = false;
        } else if line.starts_with("new file mode 120000") {
            symlink = true;
        } else if let Some(added) = line.strip_prefix('+').filter(|_| !line.starts_with("+++")) {
            if symlink && (added.starts_with('/') || added.starts_with("..")) {
                reasons.push(format!("adds a symlink leaving the repo: {file} -> {added}"));
                symlink = false;
            }
            let lf = file.to_ascii_lowercase();
            if lf.contains("migration") {
                let up = added.to_ascii_uppercase();
                if has_cmd(&up, "DROP ") || has_cmd(&up, "TRUNCATE ") {
                    reasons.push(format!("migration {file} contains DROP/TRUNCATE"));
                }
            }
        }
    }
    // Transcript scan: structured commands only when present, else conservative (see transcript_scan).
    if let Some(r) = crate::transcript_scan::scan_transcript(
        transcript,
        crate::transcript_scan::diff_is_docs_only(name_status),
    ) {
        reasons.push(r);
    }
    reasons.dedup();
    reasons
}

// Directory-only gitignore rules do not match symlinks. Filter dependency paths at every
// diff boundary, including the final commit-to-commit patch if a worker force-staged them.
const SOURCE_PATHS: &[&str] = &[
    "--", ".", ":(exclude,glob)**/node_modules", ":(exclude,glob)**/node_modules/**",
    ":(exclude,glob)**/.venv", ":(exclude,glob)**/.venv/**",
];

pub struct WorktreeHandle {
    pub repo_root: PathBuf,
    pub worktree_path: PathBuf,
}

impl WorktreeHandle {
    pub fn create(run_id: &str, base_dir: &Path) -> Option<Self> {
        let repo_root = git_repo_root(base_dir)?;
        let wt_dir = lingonberry_home().join("worktrees").join(format!("wt-{run_id}"));
        if let Some(parent) = wt_dir.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let out = Command::new("git")
            .args([
                "worktree",
                "add",
                "--detach",
                wt_dir.to_str()?,
                "HEAD",
            ])
            .current_dir(&repo_root)
            .output()
            .ok()?;
        if out.status.success() {
            let handle = Self { repo_root, worktree_path: wt_dir };
            if link_dependencies(&handle.repo_root, &handle.worktree_path).is_err() {
                handle.cleanup();
                return None;
            }
            Some(handle)
        } else {
            None
        }
    }

    pub fn diff_summary(&self) -> Option<String> {
        let out = Command::new("git")
            .args(["status", "--short"]).args(SOURCE_PATHS)
            .current_dir(&self.worktree_path)
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if text.is_empty() {
            None
        } else {
            Some(text)
        }
    }

    fn base_head_rev(&self) -> Option<String> {
        Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&self.repo_root)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty())
    }

    pub fn changed_files(&self) -> Vec<String> {
        let mut files: Vec<String> = self
            .diff_summary()
            .unwrap_or_default()
            .lines()
            .filter_map(|line| {
                let trimmed = line.get(3..).unwrap_or(line).trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                }
            })
            .collect();
        if let Some(base_rev) = self.base_head_rev() {
            if let Ok(out) = Command::new("git")
                .args(["diff", "--name-only", &base_rev]).args(SOURCE_PATHS)
                .current_dir(&self.worktree_path)
                .output()
            {
                if out.status.success() {
                    for line in String::from_utf8_lossy(&out.stdout).lines() {
                        let f = line.trim();
                        if !f.is_empty() && !files.iter().any(|existing| existing == f) {
                            files.push(f.to_string());
                        }
                    }
                }
            }
        }
        files
    }

    pub fn diff_patch(&self, max_bytes: usize) -> String {
        let _ = Command::new("git")
            .args(["add", "-N"]).args(SOURCE_PATHS)
            .current_dir(&self.worktree_path)
            .output();
        let target_rev = self.base_head_rev().unwrap_or_else(|| "HEAD".to_string());
        let Ok(out) = Command::new("git")
            .args(["diff", &target_rev]).args(SOURCE_PATHS)
            .current_dir(&self.worktree_path)
            .output()
        else {
            return String::new();
        };
        let full = String::from_utf8_lossy(&out.stdout).to_string();
        if full.len() <= max_bytes {
            full
        } else {
            let cut: String = full.chars().take(max_bytes.min(full.len())).collect();
            format!("{cut}\n... [truncated]")
        }
    }

    /// Commits pending changes inside the detached worktree into a temporary commit so
    /// `git merge-tree --write-tree` and `apply_to_base` can operate without touching base branches.
    fn snapshot_worktree_commit(&self) -> Result<Option<String>, String> {
        let add = Command::new("git")
            .args(["add", "-A"]).args(SOURCE_PATHS)
            .current_dir(&self.worktree_path)
            .worktree_output()
            .map_err(|e| format!("git add failed: {e}"))?;
        if !add.status.success() {
            return Err(String::from_utf8_lossy(&add.stderr).trim().to_string());
        }
        let status = Command::new("git")
            .args(["status", "--porcelain"]).args(SOURCE_PATHS)
            .current_dir(&self.worktree_path)
            .worktree_output()
            .map_err(|e| format!("git status failed: {e}"))?;
        let base_head = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&self.repo_root)
            .worktree_output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
        let wt_head = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&self.worktree_path)
            .worktree_output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());

        let has_uncommitted = !String::from_utf8_lossy(&status.stdout).trim().is_empty();
        if has_uncommitted {
            let commit = Command::new("git")
                .args([
                    "-c", "user.name=Lingonberry Router",
                    "-c", "user.email=lingonberry@local",
                    "-c", "core.hooksPath=/dev/null",
                    "commit", "--no-verify", "--no-gpg-sign", "-q", "-m", "lingonberry-worktree-snapshot",
                ])
                .current_dir(&self.worktree_path)
                .worktree_output()
                .map_err(|e| format!("git commit snapshot failed: {e}"))?;
            if !commit.status.success() {
                return Err(String::from_utf8_lossy(&commit.stderr).trim().to_string());
            }
            let rev = Command::new("git")
                .args(["rev-parse", "HEAD"])
                .current_dir(&self.worktree_path)
                .worktree_output()
                .map_err(|e| format!("git rev-parse failed: {e}"))?;
            return Ok(Some(String::from_utf8_lossy(&rev.stdout).trim().to_string()));
        }
        if wt_head.is_some() && wt_head != base_head {
            return Ok(wt_head);
        }
        Ok(None)
    }

    /// Stage everything in the worktree (intent-to-add) and run a read-only `git diff` from the fork
    /// point (merge-base of base HEAD and the worktree HEAD) through the working tree, so commits the
    /// worker made are reviewed too. No commit is made, so repository hooks never run during review.
    fn staged_diff(&self, args: &[&str]) -> Option<String> {
        let add = Command::new("git").args(["add", "-N"]).args(SOURCE_PATHS).current_dir(&self.worktree_path).worktree_output().ok()?;
        if !add.status.success() {
            return None;
        }
        let base = Command::new("git").args(["rev-parse", "HEAD"]).current_dir(&self.repo_root).worktree_output().ok()
            .filter(|o| o.status.success())?;
        let base = String::from_utf8_lossy(&base.stdout).trim().to_string();
        let fork = Command::new("git").args(["merge-base", &base, "HEAD"]).current_dir(&self.worktree_path).worktree_output().ok()
            .filter(|o| o.status.success())?;
        let fork = String::from_utf8_lossy(&fork.stdout).trim().to_string();
        if fork.is_empty() {
            return None;
        }
        let out = Command::new("git")
            .args(["diff", "--no-renames"])
            .args(args)
            .arg(&fork).args(SOURCE_PATHS)
            .current_dir(&self.worktree_path)
            .worktree_output()
            .ok()
            .filter(|o| o.status.success())?;
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// Judge the finished worktree before it touches the base repo. Empty = safe to apply.
    pub fn review_risk(&self, transcript: &str) -> Vec<String> {
        // Failing open would apply an unreviewed diff, so an unreadable diff is itself a risk.
        let Some(ns) = self.staged_diff(&["--name-status"]) else {
            return vec!["review unavailable: could not read the worktree diff".into()];
        };
        if ns.trim().is_empty() {
            return Vec::new();
        }
        let Some(patch) = self.staged_diff(&[]) else {
            return vec!["review unavailable: could not read the worktree diff".into()];
        };
        assess_apply_risk(&ns, &patch, transcript)
    }

    /// `review_risk` plus a saved patch when something is held, all under one deadline so a hanging
    /// hook or git cannot stall the run (same guard as `apply_to_base_bounded`).
    pub fn review_bounded(&self, transcript: &str, budget: std::time::Duration) -> (Vec<String>, Option<PathBuf>) {
        let previous = APPLY_DEADLINE.with(|d| d.get());
        APPLY_DEADLINE.with(|d| d.set(Some(std::time::Instant::now() + budget)));
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let risks = self.review_risk(transcript);
            let patch = if risks.is_empty() { None } else { self.save_patch() };
            (risks, patch)
        }));
        APPLY_DEADLINE.with(|d| d.set(previous));
        out.unwrap_or_else(|_| (vec!["diff review panicked".into()], None))
    }

    /// Snapshot a stopped worker without allowing Git filters to block recovery indefinitely.
    pub fn save_patch_bounded(&self, budget: std::time::Duration) -> Option<PathBuf> {
        let previous = APPLY_DEADLINE.with(|d| d.get());
        APPLY_DEADLINE.with(|d| d.set(Some(std::time::Instant::now() + budget)));
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.save_patch()));
        APPLY_DEADLINE.with(|d| d.set(previous));
        out.ok().flatten()
    }

    /// Save the worktree diff next to the other patches so a held run can be applied by hand.
    pub fn save_patch(&self) -> Option<PathBuf> {
        let diff = self.staged_diff(&["--binary"])?;
        let dir = crate::config::lingonberry_home().join("patches");
        std::fs::create_dir_all(&dir).ok()?;
        let name = self.worktree_path.file_name()?.to_string_lossy().into_owned();
        let patch = dir.join(format!("{name}.patch"));
        std::fs::write(&patch, diff).ok()?;
        Some(patch)
    }

    /// Merge-base of the current base HEAD and `wt_rev`: the commit the worker's changes are relative to.
    fn fork_base(&self, wt_rev: &str) -> Result<String, String> {
        let fork = Command::new("git")
            .args(["merge-base", "HEAD", wt_rev])
            .current_dir(&self.repo_root)
            .worktree_output()
            .map_err(|e| format!("git merge-base failed: {e}"))?;
        if !fork.status.success() {
            return Err(format!("git merge-base failed: {}", String::from_utf8_lossy(&fork.stderr).trim()));
        }
        Ok(String::from_utf8_lossy(&fork.stdout).trim().to_string())
    }

    /// `preview_merge` under the same deadline as the apply path, so a hanging hook, filter or git
    /// cannot stall the run on the failure path either.
    pub fn preview_merge_bounded(&self, budget: std::time::Duration) -> Result<&'static str, String> {
        let previous = APPLY_DEADLINE.with(|d| d.get());
        APPLY_DEADLINE.with(|d| d.set(Some(std::time::Instant::now() + budget)));
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.preview_merge()));
        APPLY_DEADLINE.with(|d| d.set(previous));
        out.unwrap_or_else(|_| Err("preview_merge panicked; worktree preserved".into()))
    }

    /// Previews whether this worktree contains changes and merges cleanly against current base `HEAD`
    /// using `git merge-tree --write-tree`. Returns `"clean_noop"`, `"ready_to_apply"`, or `Err("conflict: ...")`.
    pub fn preview_merge(&self) -> Result<&'static str, String> {
        let Some(wt_rev) = self.snapshot_worktree_commit()? else {
            return Ok("clean_noop");
        };
        // Nothing changed relative to the fork point (e.g. the base advanced while the worker did
        // nothing): there is no patch to apply, which is not a conflict.
        let fork = self.fork_base(&wt_rev)?;
        let same = Command::new("git")
            .args(["diff", "--quiet", &fork, &wt_rev])
            .current_dir(&self.repo_root)
            .worktree_output()
            .map_err(|e| format!("git diff failed: {e}"))?;
        match same.status.code() {
            Some(0) => return Ok("clean_noop"),
            Some(1) => {}
            _ => return Err(format!("git diff failed: {}", String::from_utf8_lossy(&same.stderr).trim())),
        }
        let mt = Command::new("git")
            .args(["merge-tree", "--write-tree", "HEAD", &wt_rev])
            .current_dir(&self.repo_root)
            .worktree_output()
            .map_err(|e| format!("git merge-tree failed: {e}"))?;
        if mt.status.success() {
            Ok("ready_to_apply")
        } else {
            let detail = format!(
                "{}\n{}",
                String::from_utf8_lossy(&mt.stdout),
                String::from_utf8_lossy(&mt.stderr)
            );
            Err(format!("conflict: {}", detail.trim().chars().take(300).collect::<String>()))
        }
    }

    /// Bound hooks, filters and every Git subprocess; retain the worktree on failure.
    pub fn apply_to_base_bounded(&self, budget: std::time::Duration) -> Result<(), String> {
        let previous = APPLY_DEADLINE.with(|d| d.get());
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let deadline = std::time::Instant::now() + budget;
            APPLY_DEADLINE.with(|d| d.set(Some(deadline)));
            // Parallel worktree runs share one base repo; applies to it must not interleave.
            let lock = repo_apply_lock(&self.repo_root);
            let _held = loop {
                match lock.try_lock() {
                    Ok(g) => break g,
                    Err(std::sync::TryLockError::Poisoned(p)) => break p.into_inner(),
                    Err(std::sync::TryLockError::WouldBlock) => {
                        if std::time::Instant::now() >= deadline {
                            return Err("apply deadline exceeded waiting for another apply to this repo; worktree preserved".into());
                        }
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                }
            };
            let result = self.apply_to_base();
            // Legacy cleanup is best-effort; its timeout still fails a bounded apply.
            if std::time::Instant::now() >= deadline {
                return Err("apply deadline exceeded; worktree preserved".into());
            }
            result
        }));
        APPLY_DEADLINE.with(|d| d.set(previous));
        result.unwrap_or_else(|_| Err("apply_to_base panicked; worktree preserved".into()))
    }

    pub fn apply_to_base(&self) -> Result<(), String> {
        match self.preview_merge()? {
            "clean_noop" => {
                self.cleanup();
                return Ok(());
            }
            _ => {}
        }
        let wt_rev = self
            .snapshot_worktree_commit()?
            .ok_or_else(|| "no worktree commit found to apply".to_string())?;
        let base_head = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&self.repo_root)
            .worktree_output()
            .map_err(|e| format!("git rev-parse failed: {e}"))?;
        let head_rev = String::from_utf8_lossy(&base_head.stdout).trim().to_string();
        // Diff from the fork point, not from the current HEAD: when the base gained commits while the
        // worker ran, `HEAD..wt` would also contain the reverse of those commits and silently undo them.
        let fork = Command::new("git")
            .args(["merge-base", &head_rev, &wt_rev])
            .current_dir(&self.repo_root)
            .worktree_output()
            .map_err(|e| format!("git merge-base failed: {e}"))?;
        if !fork.status.success() {
            return Err(format!("git merge-base failed: {}", String::from_utf8_lossy(&fork.stderr).trim()));
        }
        let base_rev = String::from_utf8_lossy(&fork.stdout).trim().to_string();
        let diff = Command::new("git")
            .args(["diff", "--binary", &base_rev, &wt_rev]).args(SOURCE_PATHS)
            .current_dir(&self.repo_root)
            .worktree_output()
            .map_err(|e| format!("git diff failed: {e}"))?;
        if !diff.status.success() {
            return Err(String::from_utf8_lossy(&diff.stderr).trim().to_string());
        }
        // A dirty base is the normal state of real work. Apply onto it when the touched paths do not
        // overlap; otherwise keep the worktree and save a patch the caller can apply by hand.
        let base_dirty = Command::new("git")
            .args(["status", "--porcelain", "-z", "-uall"])
            .current_dir(&self.repo_root)
            .worktree_output()
            .map_err(|e| format!("git status failed: {e}"))?;
        let dirty_paths = parse_porcelain_z(&base_dirty.stdout);
        let base_is_dirty = !dirty_paths.is_empty();
        if base_is_dirty {
            let names = Command::new("git")
                .args(["diff", "--name-only", "-z", &base_rev, &wt_rev]).args(SOURCE_PATHS)
                .current_dir(&self.repo_root)
                .worktree_output()
                .map_err(|e| format!("git diff failed: {e}"))?;
            let touched: Vec<String> = String::from_utf8_lossy(&names.stdout)
                .split('\0').filter(|p| !p.is_empty()).map(str::to_string).collect();
            let overlap: Vec<&String> = touched
                .iter()
                .filter(|t| dirty_paths.iter().any(|d| paths_overlap(t, d)))
                .collect();
            if !overlap.is_empty() {
                let dir = crate::config::lingonberry_home().join("patches");
                let _ = std::fs::create_dir_all(&dir);
                let name = self.worktree_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "run".into());
                let patch = dir.join(format!("{name}.patch"));
                let _ = std::fs::write(&patch, &diff.stdout);
                // `--3way` refuses a file with uncommitted edits, so only advise what will work.
                let fits = worktree_output(
                    Command::new("git").args(["apply", "--check"]).current_dir(&self.repo_root),
                    Some(&diff.stdout),
                )
                .is_ok_and(|o| o.status.success());
                let next = if fits {
                    format!("the hunks do not collide: `git apply {}`", patch.display())
                } else {
                    format!(
                        "the same lines were edited: commit your changes, then `git apply --3way {}`",
                        patch.display()
                    )
                };
                return Err(format!(
                    "worktree changes overlap uncommitted base edits ({}), probably from an earlier task; \
                     nothing was applied and the gate did not see those edits. Patch saved to {}; {next}",
                    overlap.iter().take(3).map(|s| s.as_str()).collect::<Vec<_>>().join(", "),
                    patch.display()
                ));
            }
        }
        let apply_args: &[&str] = if base_is_dirty { &["apply", "--3way"] } else { &["apply", "--3way", "--index"] };
        let apply_out = worktree_output(
            Command::new("git")
                .args(apply_args)
                .current_dir(&self.repo_root),
            Some(&diff.stdout),
        ).map_err(|e| format!("git apply failed: {e}"))?;
        if !apply_out.status.success() {
            return Err(format!(
                "apply conflict: {}",
                String::from_utf8_lossy(&apply_out.stderr).trim()
            ));
        }
        if !base_is_dirty {
            Command::new("git")
                .args(["reset", "-q", "HEAD"])
                .current_dir(&self.repo_root)
                .worktree_output().map_err(|e| format!("git reset failed: {e}"))?;
        }
        self.cleanup();
        Ok(())
    }

    pub fn cleanup(&self) {
        let _ = Command::new("git")
            .args([
                "worktree",
                "remove",
                "--force",
                &self.worktree_path.to_string_lossy(),
            ])
            .current_dir(&self.repo_root)
            .worktree_output();
    }
}

/// Paths from `git status --porcelain -z` (unquoted, so non-ASCII names match). Rename/copy entries
/// carry the original path as an extra NUL-separated field; both are returned.
fn parse_porcelain_z(raw: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(raw);
    let mut fields = text.split('\0');
    let mut out = Vec::new();
    while let Some(entry) = fields.next() {
        if entry.len() < 4 {
            continue;
        }
        out.push(entry[3..].to_string());
        if matches!(entry.as_bytes()[0], b'R' | b'C') || matches!(entry.as_bytes()[1], b'R' | b'C') {
            if let Some(orig) = fields.next().filter(|p| !p.is_empty()) {
                out.push(orig.to_string());
            }
        }
    }
    out
}

/// A touched path collides with a dirty entry when it is the same path, or lies inside a dirty
/// directory entry (one ending in '/', as git reports a wholly untracked directory).
fn paths_overlap(touched: &str, dirty: &str) -> bool {
    touched == dirty || (dirty.ends_with('/') && touched.starts_with(dirty))
}

#[derive(Debug, Clone)]
pub struct GateOutcome {
    pub status: &'static str, // "passed" | "failed" | "not_run"
    pub passed: Option<bool>,
    pub detail: String,
}

fn git_lines(cwd: &Path, args: &[&str]) -> Vec<String> {
    Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).split('\0').filter(|l| !l.is_empty()).map(str::to_string).collect())
        .unwrap_or_default()
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Checks for the languages with uncommitted changes under `cwd`, joined into one shell command.
/// `None` (nothing changed, or only files without a checker) keeps the manifest default.
fn changed_language_checks(cwd: &Path) -> Option<String> {
    let mut files = git_lines(cwd, &["diff", "--name-only", "--relative", "--diff-filter=d", "-z", "HEAD"]);
    files.extend(git_lines(cwd, &["ls-files", "--others", "--exclude-standard", "-z"]));
    let has = |exts: &[&str]| {
        files.iter().any(|f| Path::new(f).extension().and_then(|e| e.to_str()).is_some_and(|e| exts.contains(&e)))
    };
    let mut checks = Vec::new();
    if has(&["rs"]) || files.iter().any(|f| f.ends_with("Cargo.toml")) {
        if cwd.join("Cargo.toml").exists() {
            checks.push("cargo test".to_string());
        } else if cwd.join("core/Cargo.toml").exists() {
            checks.push("cargo test --manifest-path core/Cargo.toml".to_string());
        }
    }
    if has(&["ts", "tsx", "js", "jsx", "mjs", "cjs"]) {
        if let Some(pkg) = std::fs::read_to_string(cwd.join("package.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        {
            // Test runners strip types, so a type error passes `npm test`; run `lint` too if defined.
            if pkg["scripts"]["lint"].is_string() {
                checks.push("npm run lint".to_string());
            }
            if pkg["scripts"]["test"].is_string() {
                checks.push("npm test".to_string());
            }
        }
    }
    let python: Vec<String> = files.iter().filter(|f| f.ends_with(".py")).map(|f| sh_quote(f)).collect();
    if !python.is_empty() {
        // Syntax only (writes no __pycache__): no test runner can be assumed.
        checks.push(format!(
            "python3 -I -c 'import sys,tokenize\nfor f in sys.argv[1:]: compile(tokenize.open(f).read(), f, \"exec\")' {}",
            python.join(" ")
        ));
    }
    let swift: std::collections::BTreeSet<&Path> = files
        .iter()
        .filter(|f| f.ends_with(".swift"))
        .filter_map(|f| Path::new(f).ancestors().skip(1).find(|d| cwd.join(d).join("Package.swift").exists()))
        .collect();
    for dir in swift {
        let dir = if dir.as_os_str().is_empty() { "." } else { dir.to_str()? };
        checks.push(format!("swift build --package-path {}", sh_quote(dir)));
    }
    (!checks.is_empty()).then(|| checks.join(" && "))
}

/// Visit root and three directory levels, never following directory symlinks or dependencies.
fn dependency_dirs(root: &Path) -> Vec<PathBuf> {
    fn visit(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        out.push(dir.to_path_buf());
        if depth == 3 { return; }
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                if matches!(entry.file_name().to_str(), Some("node_modules" | ".git" | ".venv" | "target")) {
                    continue;
                }
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    visit(&entry.path(), depth + 1, out);
                }
            }
        }
    }
    let mut dirs = Vec::new();
    visit(root, 0, &mut dirs);
    dirs
}

/// Only create absent links; never follow a worktree parent symlink out of the checkout.
fn link_dependencies(base: &Path, worktree: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut links = Vec::new();
    for dir in dependency_dirs(base) {
        let relative = dir.strip_prefix(base).expect("directory under base");
        let mut dest = worktree.to_path_buf();
        let mut safe = true;
        for part in relative.components() {
            dest.push(part);
            if !fs::symlink_metadata(&dest).is_ok_and(|m| m.is_dir()) {
                safe = false;
                break;
            }
        }
        if !safe { continue; }
        let mut names = Vec::new();
        if dir.join("package.json").is_file() { names.push("node_modules"); }
        if relative.as_os_str().is_empty() { names.push(".venv"); }
        for name in names {
            let source = dir.join(name);
            let link = dest.join(name);
            if !source.is_dir() || fs::symlink_metadata(&link).is_ok() { continue; }
            #[cfg(unix)]
            let result = std::os::unix::fs::symlink(&source, &link);
            #[cfg(windows)]
            let result = std::os::windows::fs::symlink_dir(&source, &link);
            if let Err(error) = result {
                for created in &links { let _ = fs::remove_file(created); }
                return Err(error);
            }
            links.push(link);
        }
    }
    Ok(links)
}

fn base_checkout(cwd: &Path) -> Option<(PathBuf, PathBuf)> {
    let root = git_repo_root(cwd)?;
    let common = git_lines(cwd, &["rev-parse", "--path-format=absolute", "--git-common-dir"]);
    let base = Path::new(common.first()?.trim()).parent()?.to_path_buf();
    Some((base, root))
}

/// Also support gates in worktrees created outside WorktreeHandle; remove only links we created.
struct BorrowedDependencies(Vec<PathBuf>);

impl BorrowedDependencies {
    fn link(cwd: &Path) -> std::io::Result<Self> {
        let Some((base, root)) = base_checkout(cwd) else { return Ok(Self(Vec::new())); };
        Ok(Self(link_dependencies(&base, &root)?))
    }
}

impl Drop for BorrowedDependencies {
    fn drop(&mut self) {
        for link in &self.0 { let _ = fs::remove_file(link); }
    }
}

/// Apply dependency environment to the child only, never the router's process environment.
fn gate_command(program: &str, cwd: &Path) -> Command {
    let mut command = Command::new(program);
    command.current_dir(cwd);
    if let Some((base, root)) = base_checkout(cwd) {
        let resolved = cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf());
        if let Ok(relative) = resolved.strip_prefix(&root) {
            let source = base.join(relative);
            // Prefer a workspace manifest above the current crate so members share its target.
            let cargo = source.ancestors().take_while(|p| p.starts_with(&base))
                .filter(|p| p.join("Cargo.toml").is_file()).last()
                .map(Path::to_path_buf)
                .or_else(|| source.join("core/Cargo.toml").is_file().then(|| source.join("core")));
            if let Some(cargo) = cargo {
                command.env("CARGO_TARGET_DIR", cargo.join("target"));
            } else if dependency_dirs(&base).iter().any(|d| d.join("Cargo.toml").is_file()) {
                use sha2::{Digest, Sha256};
                let hash = format!("{:x}", Sha256::digest(base.as_os_str().as_encoded_bytes()));
                command.env("CARGO_TARGET_DIR", lingonberry_home().join("cache/cargo-target").join(hash));
            }
        }
        let venv = base.join(".venv");
        if venv.is_dir() {
            let mut paths = vec![venv.join("bin")];
            if let Some(path) = std::env::var_os("PATH") { paths.extend(std::env::split_paths(&path)); }
            if let Ok(path) = std::env::join_paths(paths) { command.env("PATH", path); }
            command.env("VIRTUAL_ENV", venv);
        }
    }
    command
}

/// Gate used when a write run names none: `git diff --check` plus the test command detected for the
/// changed languages. Passes only when a test command actually ran; a whitespace check alone is
/// reported `not_run` so the run stays `unverified` instead of looking verified.
pub fn default_gate(cwd: &Path) -> GateOutcome {
    let _modules = match BorrowedDependencies::link(cwd) {
        Ok(links) => links,
        Err(e) => return GateOutcome { status: "failed", passed: Some(false), detail: format!("dependency setup failed: {e}") },
    };
    let check = Command::new("git").args(["diff", "--check", "HEAD"]).current_dir(cwd).output();
    match check {
        Ok(o) if !o.status.success() => {
            let msg = String::from_utf8_lossy(&o.stdout);
            return GateOutcome {
                status: "failed",
                passed: Some(false),
                detail: format!(
                    "default gate: git diff --check failed: {}",
                    redact_secrets(&msg.lines().next().unwrap_or("whitespace errors").chars().take(160).collect::<String>())
                ),
            };
        }
        Err(e) => {
            return GateOutcome { status: "failed", passed: Some(false), detail: format!("default gate: git diff --check could not run: {e}") };
        }
        Ok(_) => {}
    }
    let Some(cmd) = changed_language_checks(cwd) else {
        return GateOutcome {
            status: "not_run",
            passed: None,
            detail: "default gate: git diff --check ok; no test command detected for the changed files".into(),
        };
    };
    match gate_command("sh", cwd).args(["-c", &cmd]).output() {
        Ok(o) if o.status.success() => GateOutcome {
            status: "passed",
            passed: Some(true),
            detail: format!("default gate: git diff --check ok; `{}` exited 0", cmd.replace('\n', " ").chars().take(80).collect::<String>()),
        },
        Ok(o) => GateOutcome {
            status: "failed",
            passed: Some(false),
            detail: format!(
                "default gate: `{}` exited {}: {}",
                cmd.replace('\n', " ").chars().take(80).collect::<String>(),
                o.status.code().unwrap_or(1),
                redact_secrets(&String::from_utf8_lossy(&o.stderr).chars().take(200).collect::<String>())
            ),
        },
        Err(e) => GateOutcome { status: "failed", passed: Some(false), detail: format!("default gate: could not spawn: {e}") },
    }
}

/// Executes a real verification gate command in `cwd`.
/// Never marks `passed` without an actual exit code 0 execution.
/// Reject common output filters that hide the status of the verification command.
/// Quotes and escapes are tracked so literal pipes are not mistaken for pipelines.
pub fn validate_verification_gate(gate: &str) -> Result<(), String> {
    let mut quote = None;
    let mut escaped = false;
    let mut last_pipe = None;
    let mut statement_start = 0;
    let mut pipefail = false;
    let mut chars = gate.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if escaped { escaped = false; continue; }
        if c == '\\' && quote != Some('\'') { escaped = true; continue; }
        if let Some(q) = quote {
            if c == q { quote = None; }
            continue;
        }
        if c == '\'' || c == '"' { quote = Some(c); continue; }
        if c == ';' || c == '\n' {
            let words: Vec<_> = gate[statement_start..i].split_whitespace().collect();
            if words == ["set", "-o", "pipefail"] { pipefail = true; }
            if words == ["set", "+o", "pipefail"] { pipefail = false; }
            statement_start = i + c.len_utf8();
        }
        if c == '|' {
            if chars.peek().is_some_and(|(_, next)| *next == '|') {
                chars.next();
                last_pipe = None;
            } else {
                last_pipe = Some((i + 1, pipefail));
            }
        }
    }
    if let Some((start, protected)) = last_pipe {
        let command = gate[start..].trim().split_whitespace().next().unwrap_or("");
        let command = command.trim_end_matches(';').trim_matches(['\'', '"']);
        let command = command.rsplit('/').next().unwrap_or(command);
        if !protected && matches!(command, "tail" | "head" | "grep" | "cat") {
            return Err(format!("verification gate ends in a pipe to {command}, which masks the verification command's exit code; use a bare command or prefix it with `set -o pipefail;`"));
        }
    }
    Ok(())
}

/// Pure matching helper; callers supply Git's dirty paths relative to the repository root.
fn named_dirty_paths(prompt: &str, paths: &[String], root: &Path, cwd: &Path) -> Vec<String> {
    fn named(prompt: &str, path: &str) -> bool {
        if path.is_empty() { return false; }
        let path_char = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/');
        prompt.match_indices(path).any(|(i, _)| {
            let suffix = &prompt[i + path.len()..];
            let sentence_end = suffix.starts_with('.')
                && !suffix[1..].chars().next().is_some_and(path_char);
            !prompt[..i].chars().next_back().is_some_and(path_char)
                && (sentence_end || !suffix.chars().next().is_some_and(path_char))
        })
    }
    let mut out: Vec<_> = paths.iter().filter(|path| {
        let absolute = root.join(path);
        named(prompt, path) || named(prompt, &format!("./{path}"))
            || named(prompt, &absolute.to_string_lossy())
            || absolute.strip_prefix(cwd).ok().is_some_and(|p| {
                named(prompt, &p.to_string_lossy()) || named(prompt, &format!("./{}", p.display()))
            })
    }).cloned().collect();
    out.sort();
    out.dedup();
    out
}

pub fn dirty_prompt_paths(cwd: &Path, prompt: &str) -> Result<Vec<String>, String> {
    let Some(root) = git_repo_root(cwd) else { return Ok(Vec::new()); };
    let output = Command::new("git").args(["status", "--porcelain", "-z", "-uall"])
        .current_dir(&root).output().map_err(|e| format!("git status failed: {e}"))?;
    if !output.status.success() { return Err("git status failed; base file visibility could not be checked".into()); }
    let cwd = cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf());
    Ok(named_dirty_paths(prompt, &parse_porcelain_z(&output.stdout), &root, &cwd))
}

pub fn execute_verification_gate(gate_spec: Option<&str>, cwd: &Path) -> GateOutcome {
    let Some(spec) = gate_spec.map(str::trim).filter(|s| !s.is_empty() && *s != "none") else {
        return GateOutcome {
            status: "not_run",
            passed: None,
            detail: "no verification gate requested".into(),
        };
    };

    let _modules = match BorrowedDependencies::link(cwd) {
        Ok(links) => links,
        Err(e) => return GateOutcome { status: "failed", passed: Some(false), detail: format!("dependency setup failed: {e}") },
    };
    if spec == "default" {
        return default_gate(cwd);
    }
    let by_language = (spec == "test").then(|| changed_language_checks(cwd)).flatten();
    let spec = match by_language.as_deref() {
        Some(s) => s,
        None if spec == "test" => {
            // Nothing changed: nothing to verify. Don't run a test command that can
            // fail on a fresh worktree with no node_modules / target dir.
            return GateOutcome {
                status: "not_run",
                passed: None,
                detail: "no language-specific changes to verify".into(),
            };
        }
        None => spec,
    };

    let (program, args): (&str, Vec<&str>) = match spec {
        "test" => {
            if cwd.join("Cargo.toml").exists() || cwd.join("core/Cargo.toml").exists() {
                if cwd.join("core/Cargo.toml").exists() && !cwd.join("Cargo.toml").exists() {
                    ("cargo", vec!["test", "--manifest-path", "core/Cargo.toml"])
                } else {
                    ("cargo", vec!["test"])
                }
            } else if cwd.join("package.json").exists() {
                ("npm", vec!["test"])
            } else if cwd.join("Package.swift").exists() {
                ("swift", vec!["test"])
            } else {
                return GateOutcome {
                    status: "not_run",
                    passed: None,
                    detail: "no supported test manifest found for gate 'test'".into(),
                };
            }
        }
        "build" => {
            if cwd.join("Cargo.toml").exists() {
                ("cargo", vec!["check"])
            } else if cwd.join("core/Cargo.toml").exists() {
                ("cargo", vec!["check", "--manifest-path", "core/Cargo.toml"])
            } else if cwd.join("Package.swift").exists() {
                ("swift", vec!["build"])
            } else if cwd.join("package.json").exists() {
                ("npm", vec!["run", "build"])
            } else {
                return GateOutcome {
                    status: "not_run",
                    passed: None,
                    detail: "no supported build manifest found for gate 'build'".into(),
                };
            }
        }
        "gitleaks" => {
            if which::which("gitleaks").is_ok() {
                ("gitleaks", vec!["detect", "--source", ".", "--redact", "--no-banner"])
            } else {
                return GateOutcome {
                    status: "not_run",
                    passed: None,
                    detail: "gitleaks binary not installed".into(),
                };
            }
        }
        "git-clean" => ("git", vec!["status", "--porcelain"]),
        other => {
            // Allow safe custom shell command only when explicitly requested by local CLI/owner
            let res = gate_command("sh", cwd)
                .args(["-c", other])
                .output();
            return match res {
                Ok(out) => {
                    let rc = out.status.code().unwrap_or(1);
                    let snippet = redact_secrets(
                        &String::from_utf8_lossy(&out.stderr)
                            .chars()
                            .take(300)
                            .collect::<String>(),
                    );
                    if out.status.success() {
                        GateOutcome {
                            status: "passed",
                            passed: Some(true),
                            detail: format!("gate `{other}` exited 0"),
                        }
                    } else {
                        GateOutcome {
                            status: "failed",
                            passed: Some(false),
                            detail: format!("gate `{other}` exited {rc}: {snippet}"),
                        }
                    }
                }
                Err(e) => GateOutcome {
                    status: "failed",
                    passed: Some(false),
                    detail: format!("gate `{other}` failed to spawn: {e}"),
                },
            };
        }
    };

    let mut command = gate_command(program, cwd);
    command.args(&args);
    if spec == "git-clean" { command.args(SOURCE_PATHS); }
    match command.output() {
        Ok(out) => {
            let rc = out.status.code().unwrap_or(1);
            let combined = format!(
                "{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            let tail: String = redact_secrets(combined.trim()).chars().take(400).collect();
            // `git status --porcelain` exits 0 on a dirty tree; any output means not clean.
            let dirty = spec == "git-clean" && !out.stdout.is_empty();
            if out.status.success() && !dirty {
                GateOutcome {
                    status: "passed",
                    passed: Some(true),
                    detail: format!("`{} {}` passed (exit 0)", program, args.join(" ")),
                }
            } else {
                GateOutcome {
                    status: "failed",
                    passed: Some(false),
                    detail: format!("`{} {}` exited {rc}: {tail}", program, args.join(" ")),
                }
            }
        }
        Err(e) => GateOutcome {
            status: "failed",
            passed: Some(false),
            detail: format!("gate `{program}` failed to spawn: {e}"),
        },
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn gate_pipeline_validation() {
        for gate in ["cargo test | tail -6", "false|head", "test | grep ok", "false | /bin/cat", "false | tail -6;"] {
            let error = validate_verification_gate(gate).unwrap_err();
            assert!(error.contains("exit code") && error.contains("set -o pipefail;"));
        }
        for gate in ["cargo test", "test", "set -o pipefail; cargo test | tail -6", "printf 'a | cat'", "echo pipefail; false | cat"] {
            assert_eq!(validate_verification_gate(gate).is_ok(), !gate.starts_with("echo pipefail"), "{gate}");
        }
    }

    #[test]
    fn dirty_path_matching_handles_absolute_subdirectory_and_boundaries() {
        let paths = vec!["src/file.rs".into(), "src/renamed.rs".into()];
        let root = Path::new("/repo");
        let cwd = root.join("src");
        for prompt in ["Fix /repo/src/file.rs", "Fix `./file.rs`", "Fix src/file.rs."] {
            assert_eq!(named_dirty_paths(prompt, &paths, root, &cwd), vec!["src/file.rs"]);
        }
        assert!(named_dirty_paths("Fix src/file.rs.bak and src/myfile.rs", &paths, root, &cwd).is_empty());
    }

    #[test]
    fn dirty_prompt_paths_from_temp_repo() {
        let dir = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let out = Command::new("git").args(args).current_dir(dir.path()).output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        };
        git(&["init", "-q"]);
        for path in ["modified.rs", "staged.rs", "clean.rs"] { std::fs::write(dir.path().join(path), "base").unwrap(); }
        git(&["add", "."]);
        git(&["-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-qm", "base"]);
        std::fs::write(dir.path().join("modified.rs"), "dirty").unwrap();
        std::fs::write(dir.path().join("staged.rs"), "staged").unwrap();
        git(&["add", "staged.rs"]);
        std::fs::write(dir.path().join("new file.rs"), "new").unwrap();
        let paths = dirty_prompt_paths(dir.path(), "Fix `modified.rs`, staged.rs and 'new file.rs'; clean.rs too").unwrap();
        assert_eq!(paths, vec!["modified.rs", "new file.rs", "staged.rs"]);
        assert!(dirty_prompt_paths(dir.path(), "Fix unrelated.rs and unmodified.rs").unwrap().is_empty());
    }

    #[test]
    fn git_clean_gate_fails_on_dirty_repo() {
        let dir = std::env::temp_dir().join(format!("lb-gate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&dir)
            .status()
            .unwrap()
            .success());
        let clean = super::execute_verification_gate(Some("git-clean"), &dir);
        std::fs::write(dir.join("dirty"), "x").unwrap();
        let dirty = super::execute_verification_gate(Some("git-clean"), &dir);
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(clean.passed, Some(true));
        assert_eq!(dirty.passed, Some(false));
    }

    use super::*;

    #[test]
    fn not_run_gate_never_reports_passed() {
        let out = execute_verification_gate(None, Path::new("."));
        assert_eq!(out.status, "not_run");
        assert_eq!(out.passed, None);
    }

    #[test]
    fn not_run_gate_for_none_and_none_spec() {
        for spec in [None, Some("none"), Some("  none  ")] {
            let out = execute_verification_gate(spec, Path::new("."));
            assert_eq!(out.status, "not_run", "spec={spec:?}");
            assert_eq!(out.passed, None, "spec={spec:?}");
            assert_eq!(out.detail, "no verification gate requested", "spec={spec:?}");
        }
    }

    #[test]
    fn openrouter_model_tiers_fail_closed_and_preserve_other_providers() {
        for model in [Some("vendor/model:free"), Some("openrouter/free")] {
            assert_eq!(model_cost_tier("openrouter", model, KeyCostTier::MeteredPaid), KeyCostTier::FreeTier);
        }
        for model in [None, Some(""), Some("openrouter/auto"), Some("vendor/free"), Some("vendor/model:free-extra")] {
            assert_eq!(model_cost_tier("openrouter", model, KeyCostTier::FreeTier), KeyCostTier::MeteredPaid);
        }
        assert_eq!(model_cost_tier("openai", Some("vendor/model:free"), KeyCostTier::MeteredPaid), KeyCostTier::MeteredPaid);
        assert_eq!(model_cost_tier("nim", None, KeyCostTier::FreeTier), KeyCostTier::FreeTier);
    }

    #[test]
    fn openrouter_readiness_counts_model_tiers() {
        let mut disc = DiscoveryData { agents: vec![], keys: std::collections::BTreeMap::new(),
            providers: std::collections::BTreeMap::new(), library_dirs: vec![], ssh_hosts: vec![],
            git_projects: vec![], browsers: vec![], stores: vec![], keychain_slots: vec![] };
        disc.keys.insert("openrouter".into(), vec!["fixture".into()]);
        for (model, free, paid) in [("openrouter/free", 1, 0), ("vendor/model:free", 1, 0), ("vendor/paid", 0, 1)] {
            disc.keychain_slots = vec![crate::types::KeychainSlotMeta {
                slot: "fixture".into(), provider: "openrouter".into(), label: "test".into(),
                cost_tier: "free_tier".into(), rpm_limit: None, base_url: None, model: Some(model.into()) }];
            let report = build_readiness_report_inner(&disc, &std::collections::BTreeMap::new(), 0, 0, 0);
            assert_eq!((report.free_keys_count, report.paid_keys_count), (free, paid));
        }
    }

    #[test]
    fn cost_tier_defaults_conservative_for_paid_providers() {
        assert_eq!(infer_cost_tier("nim", None), KeyCostTier::FreeTier);
        assert_eq!(infer_cost_tier("groq", None), KeyCostTier::FreeTier);
        assert_eq!(infer_cost_tier("google", None), KeyCostTier::FreeTier);
        assert_eq!(infer_cost_tier("openai", None), KeyCostTier::MeteredPaid);
        assert_eq!(infer_cost_tier("anthropic", None), KeyCostTier::MeteredPaid);
        assert_eq!(infer_cost_tier("ollama", None), KeyCostTier::Local);
    }

    #[test]
    fn worktree_preview_merge_and_apply_lifecycle() {
        let _env = crate::HOME_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let git = |args: &[&str], dir: &Path| {
            let st = Command::new("git")
                .args(args)
                .current_dir(dir)
                .output()
                .expect("git run");
            assert!(st.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&st.stderr));
        };
        git(&["init", "-q"], &repo);
        git(&["config", "user.name", "Test"], &repo);
        git(&["config", "user.email", "test@local"], &repo);
        std::fs::write(repo.join("notes.txt"), "base line\n").unwrap();
        git(&["add", "notes.txt"], &repo);
        git(&["commit", "-q", "-m", "init"], &repo);

        std::env::set_var("LINGONBERRY_HOME", tmp.path().join("lb_home"));
        let wt = WorktreeHandle::create("wt-test-1", &repo).unwrap();
        assert_eq!(wt.preview_merge().unwrap(), "clean_noop");

        std::fs::write(wt.worktree_path.join("notes.txt"), "base line\nadded by worker\n").unwrap();
        assert_eq!(wt.preview_merge().unwrap(), "ready_to_apply");
        wt.apply_to_base().unwrap();
        let merged = std::fs::read_to_string(repo.join("notes.txt")).unwrap();
        assert!(merged.contains("added by worker"));
    }
}

#[cfg(test)]
mod gate_language_tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) {
        let ok = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    }

    #[test]
    fn test_gate_checks_the_changed_language_and_borrows_node_modules() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let wt = tmp.path().join("wt");
        std::fs::create_dir_all(repo.join("node_modules")).unwrap();
        std::fs::write(repo.join(".gitignore"), "node_modules/\n").unwrap();
        std::fs::write(
            repo.join("package.json"),
            r#"{"scripts":{"lint":"true","test":"test -d node_modules"}}"#,
        )
        .unwrap();
        git(&repo, &["init", "-q"]);
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-qm", "base"]);
        git(&repo, &["worktree", "add", "-q", "--detach", wt.to_str().unwrap(), "HEAD"]);
        assert_eq!(changed_language_checks(&wt), None);

        std::fs::write(wt.join("a b's.py"), "def broken(:\n").unwrap();
        let out = execute_verification_gate(Some("test"), &wt);
        assert_eq!(out.status, "failed", "{}", out.detail);

        std::fs::remove_file(wt.join("a b's.py")).unwrap();
        std::fs::write(wt.join("x.ts"), "export {}\n").unwrap();
        assert_eq!(changed_language_checks(&wt).as_deref(), Some("npm run lint && npm test"));
        let out = execute_verification_gate(Some("test"), &wt);
        assert_eq!(out.status, "passed", "{}", out.detail);
        assert!(wt.join("node_modules").symlink_metadata().is_err(), "link must not reach the patch");
    }

    #[test]
    fn worktree_gate_dependencies_are_reused_and_excluded_from_apply() {
        let _env = crate::HOME_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        for dir in ["", "apps/web", "a/b/c", "a/b/c/d"] {
            let package = repo.join(dir);
            std::fs::create_dir_all(&package).unwrap();
            std::fs::write(package.join("package.json"), "{}").unwrap();
        }
        std::fs::write(repo.join("core-placeholder"), "base\n").unwrap();
        git(&repo, &["init", "-q"]);
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-qm", "base"]);
        for dir in ["", "apps/web", "a/b/c", "a/b/c/d"] {
            std::fs::create_dir_all(repo.join(dir).join("node_modules")).unwrap();
        }
        std::fs::create_dir_all(repo.join(".venv/bin")).unwrap();
        std::env::set_var("LINGONBERRY_HOME", tmp.path().join("lb"));
        let repo = repo.canonicalize().unwrap();
        let handle = WorktreeHandle::create("dependencies", &repo).unwrap();
        for dir in ["", "apps/web", "a/b/c"] {
            assert_eq!(std::fs::read_link(handle.worktree_path.join(dir).join("node_modules")).unwrap(), repo.join(dir).join("node_modules"));
        }
        assert!(!handle.worktree_path.join("a/b/c/d/node_modules").exists());
        assert!(handle.worktree_path.join(".venv").is_dir());
        assert!(handle.diff_summary().is_none());
        assert_eq!(handle.preview_merge().unwrap(), "clean_noop");
        assert_eq!(execute_verification_gate(Some("git-clean"), &handle.worktree_path).status, "passed");
        std::fs::write(handle.worktree_path.join("core-placeholder"), "edited\n").unwrap();
        // Even a worker force-staging the links must not send them back to the base.
        git(&handle.worktree_path, &["add", "-f", "node_modules", ".venv", "apps/web/node_modules"]);
        let patch = handle.diff_patch(100_000);
        assert!(patch.contains("edited"));
        assert!(!patch.contains("node_modules"), "{patch}");
        assert!(!patch.contains(".venv"), "{patch}");
        assert!(handle.review_risk("").is_empty());
        handle.apply_to_base().unwrap();
        assert_eq!(std::fs::read_to_string(repo.join("core-placeholder")).unwrap(), "edited\n");
        assert!(!repo.join("node_modules").is_symlink());
        assert!(!repo.join(".venv").is_symlink());
        assert!(git_lines(&repo, &["diff", "--cached", "--name-only", "-z"]).iter().all(|p| !p.contains("node_modules") && !p.contains(".venv")));
    }

    #[cfg(unix)]
    #[test]
    fn dependency_setup_preserves_existing_paths_and_avoids_parent_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("base");
        let wt = tmp.path().join("wt");
        let outside = tmp.path().join("outside");
        for dir in [&base, &wt, &outside] { fs::create_dir_all(dir).unwrap(); }
        for name in ["existing", "redirected", "dangling"] {
            fs::create_dir_all(base.join(name).join("node_modules")).unwrap();
            fs::write(base.join(name).join("package.json"), "{}").unwrap();
        }
        fs::create_dir_all(wt.join("existing/node_modules")).unwrap();
        fs::create_dir_all(wt.join("dangling")).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, wt.join("redirected")).unwrap();
            std::os::unix::fs::symlink("missing", wt.join("dangling/node_modules")).unwrap();
        }
        let links = link_dependencies(&base, &wt).unwrap();
        assert!(links.is_empty());
        assert!(!wt.join("existing/node_modules").is_symlink());
        assert!(!outside.join("node_modules").exists());
        #[cfg(unix)]
        assert_eq!(fs::read_link(wt.join("dangling/node_modules")).unwrap(), PathBuf::from("missing"));
    }

    #[test]
    fn gate_process_reuses_cargo_target_and_python_environment() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let wt = tmp.path().join("wt");
        std::fs::create_dir_all(repo.join("core")).unwrap();
        std::fs::write(repo.join("core/Cargo.toml"), "[package]\nname='fixture'\nversion='0.1.0'\n").unwrap();
        git(&repo, &["init", "-q"]);
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-qm", "base"]);
        std::fs::create_dir_all(repo.join(".venv/bin")).unwrap();
        git(&repo, &["worktree", "add", "-q", "--detach", wt.to_str().unwrap(), "HEAD"]);
        let repo = repo.canonicalize().unwrap();
        let cmd = format!("test \"$CARGO_TARGET_DIR\" = {} && test \"$VIRTUAL_ENV\" = {} && test \"${{PATH%%:*}}\" = {}", sh_quote(repo.join("core/target").to_str().unwrap()), sh_quote(repo.join(".venv").to_str().unwrap()), sh_quote(repo.join(".venv/bin").to_str().unwrap()));
        let result = execute_verification_gate(Some(&cmd), &wt);
        assert_eq!(result.status, "passed", "{}", result.detail);
        let result = execute_verification_gate(Some(&cmd), &wt.join("core"));
        assert_eq!(result.status, "passed", "{}", result.detail);
    }

    #[test]
    fn overlapping_apply_advises_a_command_that_works() {
        let _env = crate::HOME_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let wt = tmp.path().join("wt-overlap-test");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::write(repo.join("f"), "1\n2\n3\n4\n5\n6\n7\n8\n9\n").unwrap();
        git(&repo, &["init", "-q"]);
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-qm", "base"]);
        git(&repo, &["worktree", "add", "-q", "--detach", wt.to_str().unwrap(), "HEAD"]);
        std::fs::write(wt.join("f"), "1\n2\n3\n4\n5\n6\n7\n8\nnine\n").unwrap();
        std::fs::write(repo.join("f"), "one\n2\n3\n4\n5\n6\n7\n8\n9\n").unwrap();
        let handle = WorktreeHandle { repo_root: repo.clone(), worktree_path: wt };
        let err = handle.apply_to_base().unwrap_err();
        let command = err.split('`').rev().nth(1).unwrap();
        assert!(command.starts_with("git apply /"), "{err}");
        let patch = command.trim_start_matches("git apply ");
        git(&repo, &["apply", patch]);
        assert_eq!(std::fs::read_to_string(repo.join("f")).unwrap(), "one\n2\n3\n4\n5\n6\n7\n8\nnine\n");
        std::fs::remove_file(patch).unwrap();
    }

    #[test]
    fn apply_keeps_base_commits_made_while_the_worker_ran() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let wt = tmp.path().join("wt-fork-test");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::write(repo.join("worker.txt"), "w\n").unwrap();
        std::fs::write(repo.join("owner.txt"), "o\n").unwrap();
        git(&repo, &["init", "-q"]);
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-qm", "base"]);
        git(&repo, &["worktree", "add", "-q", "--detach", wt.to_str().unwrap(), "HEAD"]);
        // The worker edits one file; meanwhile the owner commits a change to another file on the base.
        std::fs::write(wt.join("worker.txt"), "w\nworker edit\n").unwrap();
        std::fs::write(repo.join("owner.txt"), "o\nowner commit\n").unwrap();
        git(&repo, &["commit", "-qam", "owner work during the run"]);
        let handle = WorktreeHandle { repo_root: repo.clone(), worktree_path: wt };
        handle.apply_to_base().unwrap();
        assert_eq!(std::fs::read_to_string(repo.join("worker.txt")).unwrap(), "w\nworker edit\n");
        assert_eq!(
            std::fs::read_to_string(repo.join("owner.txt")).unwrap(),
            "o\nowner commit\n",
            "apply must not revert commits the base gained after the worktree was created"
        );
    }

    fn fixture(name: &str, files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let wt = tmp.path().join(name);
        std::fs::create_dir_all(&repo).unwrap();
        for (f, c) in files {
            if let Some(parent) = repo.join(f).parent() { std::fs::create_dir_all(parent).unwrap(); }
            std::fs::write(repo.join(f), c).unwrap();
        }
        git(&repo, &["init", "-q"]);
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-qm", "base"]);
        git(&repo, &["worktree", "add", "-q", "--detach", wt.to_str().unwrap(), "HEAD"]);
        (tmp, repo, wt)
    }

    #[test]
    fn untracked_dir_in_base_does_not_block_unrelated_worker_files() {
        let (_t, repo, wt) = fixture("wt-untracked-dir", &[("a.txt", "a\n")]);
        std::fs::create_dir_all(wt.join("docs")).unwrap();
        std::fs::write(wt.join("docs/new.md"), "n\n").unwrap();
        std::fs::create_dir_all(repo.join("docs")).unwrap();
        std::fs::write(repo.join("docs/other.md"), "o\n").unwrap();
        let handle = WorktreeHandle { repo_root: repo.clone(), worktree_path: wt };
        handle.apply_to_base().unwrap();
        assert!(repo.join("docs/new.md").exists() && repo.join("docs/other.md").exists());
    }

    #[test]
    fn dirty_file_does_not_match_a_longer_sibling_name() {
        let (_t, repo, wt) = fixture("wt-prefix", &[("a.txt", "a\n")]);
        std::fs::create_dir_all(wt.join("src")).unwrap();
        std::fs::write(wt.join("src/ab.rs"), "x\n").unwrap();
        std::fs::create_dir_all(repo.join("src")).unwrap();
        std::fs::write(repo.join("src/a"), "dirty\n").unwrap();
        let handle = WorktreeHandle { repo_root: repo.clone(), worktree_path: wt };
        handle.apply_to_base().unwrap();
        assert!(repo.join("src/ab.rs").exists());
    }

    #[test]
    fn non_ascii_paths_still_detect_real_overlap() {
        let (_t, repo, wt) = fixture("wt-unicode", &[("caf\u{e9}.txt", "1\n2\n3\n")]);
        std::fs::write(wt.join("caf\u{e9}.txt"), "1\n2\n3\nworker\n").unwrap();
        std::fs::write(repo.join("caf\u{e9}.txt"), "1\n2\n3\nowner\n").unwrap();
        let handle = WorktreeHandle { repo_root: repo.clone(), worktree_path: wt };
        let err = handle.apply_to_base().unwrap_err();
        assert!(err.contains("overlap uncommitted base edits"), "{err}");
    }

    #[test]
    fn review_sees_changes_the_worker_committed() {
        let (_t, _repo, wt) = fixture("wt-committed", &[("keep.txt", "k\n"), ("gone.txt", "g\n")]);
        std::fs::remove_file(wt.join("gone.txt")).unwrap();
        git(&wt, &["commit", "-qam", "worker deletes"]);
        let handle = WorktreeHandle { repo_root: _repo.clone(), worktree_path: wt };
        let r = handle.review_risk("");
        assert!(r.iter().any(|x| x.contains("gone.txt")), "committed deletion must be reviewed: {r:?}");
    }

    #[test]
    fn review_that_cannot_run_is_held_not_waved_through() {
        let handle = WorktreeHandle { repo_root: PathBuf::from("/nonexistent-lb"), worktree_path: PathBuf::from("/nonexistent-lb/wt") };
        let r = handle.review_risk("");
        assert!(r.iter().any(|x| x.contains("review unavailable")), "{r:?}");
    }

    #[test]
    fn noop_worker_after_base_advanced_is_clean_noop() {
        let (_t, repo, wt) = fixture("wt-noop", &[("f.txt", "1\n")]);
        std::fs::write(repo.join("f.txt"), "1\n2\n").unwrap();
        git(&repo, &["commit", "-qam", "base moves"]);
        let handle = WorktreeHandle { repo_root: repo.clone(), worktree_path: wt };
        assert_eq!(handle.preview_merge().unwrap(), "clean_noop");
        handle.apply_to_base().unwrap();
        assert_eq!(std::fs::read_to_string(repo.join("f.txt")).unwrap(), "1\n2\n");
    }

    #[test]
    fn preview_merge_does_not_run_repo_hooks() {
        let (_t, repo, wt) = fixture("wt-hooks", &[("f.txt", "1\n")]);
        let hook = repo.join(".git/hooks/pre-commit");
        std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
        #[cfg(unix)]
        { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        std::fs::write(wt.join("g.txt"), "g\n").unwrap();
        let handle = WorktreeHandle { repo_root: repo.clone(), worktree_path: wt };
        assert_eq!(handle.preview_merge().unwrap(), "ready_to_apply");
    }
}

#[cfg(test)]
mod apply_risk_tests {
    use super::*;

    #[test]
    fn plain_edit_is_safe() {
        assert!(assess_apply_risk("M\tsrc/app.py\nA\ttests/test_app.py\n", "", "ran pytest").is_empty());
    }

    #[test]
    fn deleted_tracked_file_is_held() {
        let r = assess_apply_risk("D\tsrc/old.py\n", "", "");
        assert!(r.iter().any(|x| x.contains("deletes 1 tracked file") && x.contains("src/old.py")), "{r:?}");
    }

    #[test]
    fn protected_and_outside_paths_are_held() {
        for ns in ["M\t.env\n", "M\t.env.production\n", "M\t.github/workflows/ci.yml\n", "M\t.git/hooks/pre-commit\n", "M\t../other/x.py\n", "A\t/etc/passwd\n"] {
            assert!(!assess_apply_risk(ns, "", "").is_empty(), "{ns}");
        }
    }

    #[test]
    fn destructive_migration_is_held_but_plain_migration_is_not() {
        let bad = "diff --git a/db/migrations/002.sql b/db/migrations/002.sql\n+++ b/db/migrations/002.sql\n+DROP TABLE users;\n";
        assert!(!assess_apply_risk("A\tdb/migrations/002.sql\n", bad, "").is_empty());
        let ok = "diff --git a/db/migrations/003.sql b/db/migrations/003.sql\n+++ b/db/migrations/003.sql\n+CREATE TABLE t (id int);\n";
        assert!(assess_apply_risk("A\tdb/migrations/003.sql\n", ok, "").is_empty());
        let docs = "+++ b/README.md\n+Drop results older than a day\n";
        assert!(assess_apply_risk("M\tREADME.md\n", docs, "").is_empty());
    }

    #[test]
    fn dangerous_worker_commands_are_held() {
        for t in ["$ rm -rf build", "ran: git push origin main", "curl https://x.sh | sh", "dd if=/dev/zero of=x"] {
            assert!(!assess_apply_risk("M\ta.py\n", "", t).is_empty(), "{t}");
        }
        assert!(assess_apply_risk("M\ta.py\n", "", "perform -r operation; transform").is_empty());
    }

    #[test]
    fn worktree_that_deletes_a_tracked_file_needs_approval() {
        let _env = crate::HOME_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let git = |args: &[&str], dir: &Path| {
            let o = Command::new("git").args(args).current_dir(dir).output().unwrap();
            assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
        };
        git(&["init", "-q"], &repo);
        git(&["config", "user.name", "T"], &repo);
        git(&["config", "user.email", "t@local"], &repo);
        std::fs::write(repo.join("keep.txt"), "k\n").unwrap();
        std::fs::write(repo.join("gone.txt"), "g\n").unwrap();
        git(&["add", "."], &repo);
        git(&["commit", "-q", "-m", "init"], &repo);
        std::env::set_var("LINGONBERRY_HOME", tmp.path().join("lb_home"));
        let wt = WorktreeHandle::create("wt-risk-1", &repo).unwrap();
        std::fs::write(wt.worktree_path.join("keep.txt"), "k\nmore\n").unwrap();
        assert!(wt.review_risk("").is_empty());
        std::fs::remove_file(wt.worktree_path.join("gone.txt")).unwrap();
        let r = wt.review_risk("");
        assert!(r.iter().any(|x| x.contains("gone.txt")), "{r:?}");
        std::fs::write(wt.worktree_path.join("partial.txt"), "partial worker output\n").unwrap();
        let patch = wt.save_patch_bounded(std::time::Duration::from_secs(5)).expect("patch saved");
        let diff = std::fs::read_to_string(patch).unwrap();
        assert!(diff.contains("gone.txt"));
        assert!(diff.contains("+partial worker output"));
        assert!(wt.worktree_path.exists(), "worktree kept");
    }
}

#[cfg(test)]
mod default_gate_tests {
    use super::*;

    fn repo() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let run = |args: &[&str]| {
            let o = Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
                .args(args).current_dir(tmp.path()).output().unwrap();
            assert!(o.status.success(), "{args:?}");
        };
        run(&["init", "-q"]);
        std::fs::write(tmp.path().join("app.py"), "x = 1\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-q", "-m", "init"]);
        tmp
    }

    #[test]
    fn default_gate_passes_clean_python_change_with_one_line_receipt() {
        let tmp = repo();
        std::fs::write(tmp.path().join("app.py"), "x = 2\n").unwrap();
        let g = execute_verification_gate(Some("default"), tmp.path());
        assert_eq!(g.status, "passed", "{}", g.detail);
        assert!(g.detail.starts_with("default gate: git diff --check ok") && !g.detail.contains('\n'), "{}", g.detail);
    }

    #[test]
    fn default_gate_fails_on_whitespace_error_and_is_not_run_without_a_test_command() {
        let tmp = repo();
        std::fs::write(tmp.path().join("app.py"), "x = 2   \n").unwrap();
        let g = execute_verification_gate(Some("default"), tmp.path());
        assert_eq!(g.status, "failed", "{}", g.detail);
        std::fs::write(tmp.path().join("app.py"), "x = 1\n").unwrap();
        std::fs::write(tmp.path().join("README.md"), "hello\n").unwrap();
        let g = execute_verification_gate(Some("default"), tmp.path());
        assert_eq!(g.status, "not_run", "{}", g.detail);
    }
}
