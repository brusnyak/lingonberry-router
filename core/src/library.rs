use crate::config::{lingonberry_home, Config};
use crate::discovery::redact_secrets;
use crate::storage::SqliteStore;
use crate::types::{
    DiscoveryData, PromptTemplate, PromptVariable, RenderedPrompt, SkillDocument, SkillIndexEntry,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

fn sha256_short(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    let hex = format!("{:x}", hasher.finalize());
    hex.chars().take(12).collect()
}

pub fn expand_tilde(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    } else if trimmed == "~" {
        if let Some(home) = dirs::home_dir() {
            return home;
        }
    }
    PathBuf::from(trimmed)
}

pub fn archive_skills_root() -> PathBuf {
    lingonberry_home().join("archive").join("skills")
}

#[derive(Default)]
struct ParsedAssetMeta {
    kind: Option<String>,
    name: Option<String>,
    description: Option<String>,
    aliases: Vec<String>,
    tags: Vec<String>,
    invocation: Option<String>,
    gate: Option<String>,
    body: String,
}

fn push_list_items(raw: &str, out: &mut Vec<String>) {
    let cleaned = raw.trim().trim_start_matches('[').trim_end_matches(']');
    for item in cleaned.split(',') {
        let tok = item.trim().trim_matches('"').trim_matches('\'').trim();
        if !tok.is_empty() && !out.iter().any(|e| e.eq_ignore_ascii_case(tok)) {
            out.push(tok.to_string());
        }
    }
}

fn parse_frontmatter(raw: &str) -> ParsedAssetMeta {
    let mut meta = ParsedAssetMeta::default();
    let mut body = raw;

    if let Some(after) = raw.strip_prefix("---\n").or_else(|| raw.strip_prefix("---\r\n")) {
        if let Some(end) = after.find("\n---") {
            let header = &after[..end];
            body = after[end + 4..].trim_start();
            let mut active_list: Option<&'static str> = None;

            for line in header.lines() {
                let trimmed = line.trim();
                if let Some(item) = trimmed.strip_prefix("- ") {
                    let clean = item.trim().trim_matches('"').trim_matches('\'');
                    if !clean.is_empty() {
                        match active_list {
                            Some("aliases") => {
                                if !meta.aliases.iter().any(|e| e.eq_ignore_ascii_case(clean)) {
                                    meta.aliases.push(clean.to_string());
                                }
                            }
                            Some("tags") => {
                                if !meta.tags.iter().any(|e| e.eq_ignore_ascii_case(clean)) {
                                    meta.tags.push(clean.to_string());
                                }
                            }
                            _ => {}
                        }
                    }
                    continue;
                }

                active_list = None;
                if let Some(v) = trimmed.strip_prefix("name:") {
                    let val = v.trim().trim_matches('"').trim_matches('\'');
                    if !val.is_empty() {
                        meta.name = Some(val.to_string());
                    }
                } else if let Some(v) = trimmed.strip_prefix("kind:") {
                    let val = v.trim().trim_matches('"').trim_matches('\'').to_ascii_lowercase();
                    if matches!(val.as_str(), "skill" | "command" | "hook" | "loop" | "agent") {
                        meta.kind = Some(val);
                    }
                } else if let Some(v) = trimmed.strip_prefix("description:") {
                    let val = v.trim().trim_matches('"').trim_matches('\'');
                    if !val.is_empty() {
                        meta.description = Some(val.to_string());
                    }
                } else if let Some(v) = trimmed.strip_prefix("invocation:") {
                    let val = v.trim().trim_matches('"').trim_matches('\'');
                    if !val.is_empty() {
                        meta.invocation = Some(val.to_string());
                    }
                } else if let Some(v) = trimmed.strip_prefix("gate:") {
                    let val = v.trim().trim_matches('"').trim_matches('\'');
                    if !val.is_empty() {
                        meta.gate = Some(val.to_string());
                    }
                } else if let Some(v) = trimmed.strip_prefix("tags:") {
                    if v.trim().is_empty() {
                        active_list = Some("tags");
                    } else {
                        push_list_items(v, &mut meta.tags);
                    }
                } else if let Some(v) = trimmed.strip_prefix("aliases:").or_else(|| trimmed.strip_prefix("triggers:")) {
                    if v.trim().is_empty() {
                        active_list = Some("aliases");
                    } else {
                        push_list_items(v, &mut meta.aliases);
                    }
                }
            }
        }
    }

    if meta.description.is_none() {
        meta.description = body
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('#'))
            .map(|l| l.chars().take(180).collect());
    }

    meta.body = body.to_string();
    meta
}

fn infer_kind_from_path(root: &Path, file_path: &Path) -> &'static str {
    let check = format!(
        "{}/{}",
        root.to_string_lossy().to_ascii_lowercase(),
        file_path.to_string_lossy().to_ascii_lowercase()
    );
    if check.contains("/commands/") || check.ends_with("/commands") {
        "command"
    } else if check.contains("/hooks/") || check.ends_with("/hooks") {
        "hook"
    } else if check.contains("/loops/") || check.ends_with("/loops") {
        "loop"
    } else if check.contains("/agents/") || check.ends_with("/agents") {
        "agent"
    } else {
        "skill"
    }
}

fn default_aliases_for_name(name: &str) -> &'static [&'static str] {
    match name {
        "systematic-debugging" => &[
            "prove it",
            "reproducible failing case",
            "root cause",
            "flaky test",
            "bisect",
            "stack trace",
        ],
        "architecture-first-build" => &[
            "architecture first",
            "modular build",
            "design boundaries",
            "refactor",
        ],
        "secure-review-constitution" => &[
            "tear apart",
            "security audit",
            "gitleaks",
            "auth review",
            "secret leak",
        ],
        "deep-retrieval-brief" => &[
            "brainstorm",
            "tradeoffs",
            "research plan",
            "brief",
        ],
        _ => &[],
    }
}

fn collect_skill_files(root: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 4 || !root.exists() {
        return;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let root_lower = root.to_string_lossy().to_ascii_lowercase();
    let allow_top_level_docs = root_lower.contains("commands")
        || root_lower.contains("hooks")
        || root_lower.contains("loops")
        || root_lower.contains("agents");

    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if file_name.starts_with('.') || file_name == "node_modules" || file_name == "target" {
            continue;
        }
        if path.is_dir() {
            let skill_md = path.join("SKILL.md");
            if skill_md.is_file() {
                out.push(skill_md);
            } else {
                collect_skill_files(&path, depth + 1, out);
            }
        } else if path.is_file() {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if ext == "md" && file_name != "README.md" && (depth == 0 || allow_top_level_docs) {
                out.push(path);
            } else if ext == "json" && allow_top_level_docs {
                out.push(path);
            }
        }
    }
}

fn parse_json_manifest(raw: &str) -> Option<ParsedAssetMeta> {
    let val: serde_json::Value = serde_json::from_str(raw).ok()?;
    let name = val.get("name").and_then(|v| v.as_str()).map(str::to_string)?;
    let description = val
        .get("description")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let kind = val.get("kind").and_then(|v| v.as_str()).map(str::to_string);
    let aliases = val
        .get("aliases")
        .or_else(|| val.get("triggers"))
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let tags = val
        .get("tags")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let invocation = val.get("invocation").and_then(|v| v.as_str()).map(str::to_string);
    let gate = val.get("gate").and_then(|v| v.as_str()).map(str::to_string);
    Some(ParsedAssetMeta {
        kind,
        name: Some(name),
        description,
        aliases,
        tags,
        invocation,
        gate,
        body: raw.to_string(),
    })
}

/// Indexes cold/uninstalled skill vaults + harness-neutral asset roots (skills, commands, hooks,
/// loops, agents) into SQLite FTS5 using metadata ONLY (never bodies) so caller context stays lean.
pub fn index_skill_catalog(
    cfg: &Config,
    disc: &DiscoveryData,
    trusted_cwd: Option<&Path>,
    store: &SqliteStore,
) -> Vec<SkillIndexEntry> {
    index_skill_catalog_with_archive(cfg, disc, trusted_cwd, store, &archive_skills_root())
}

pub fn index_skill_catalog_with_archive(
    cfg: &Config,
    disc: &DiscoveryData,
    trusted_cwd: Option<&Path>,
    store: &SqliteStore,
    cold_archive_root: &Path,
) -> Vec<SkillIndexEntry> {
    let mut roots: Vec<(PathBuf, &str)> = Vec::new();
    for vault in &cfg.skill_vault_paths {
        let p = expand_tilde(vault);
        if p.exists() {
            roots.push((p, "cold_vault"));
        }
    }
    if let Some(cwd) = trusted_cwd {
        for sub in ["skills", "commands", "hooks", "loops", "agents"] {
            let local_dir = cwd.join(".lingonberry").join(sub);
            if local_dir.exists() {
                roots.push((local_dir, "workspace"));
            }
        }
        for sub in ["skills", "commands", "agents"] {
            let local_claude = cwd.join(".claude").join(sub);
            if local_claude.exists() {
                roots.push((local_claude, "workspace"));
            }
        }
    }
    for root in &cfg.user_asset_roots {
        let p = expand_tilde(root);
        if p.exists() {
            roots.push((p, "global"));
        }
    }
    for lib in &disc.library_dirs {
        let p = PathBuf::from(lib);
        if p.exists() {
            let kind = if lib.contains("mini-harness") || lib.contains(".lingonberry/harness") {
                "mini_harness"
            } else {
                "global"
            };
            roots.push((p, kind));
        }
    }
    if cold_archive_root.exists() {
        roots.push((cold_archive_root.to_path_buf(), "cold_archive"));
    }

    let mut seen_paths = BTreeSet::new();
    let mut seen_ids = BTreeSet::new();
    let mut entries = Vec::new();
    for (vault_root, source_kind) in roots {
        let mut files = Vec::new();
        collect_skill_files(&vault_root, 0, &mut files);
        for file_path in files {
            let canonical_str = file_path.to_string_lossy().into_owned();
            if !seen_paths.insert(canonical_str.clone()) {
                continue;
            }
            let Ok(raw) = fs::read_to_string(&file_path) else {
                continue;
            };
            let is_json = file_path.extension().and_then(|e| e.to_str()) == Some("json");
            let meta = if is_json {
                let Some(parsed) = parse_json_manifest(&raw) else {
                    continue;
                };
                parsed
            } else {
                parse_frontmatter(&raw)
            };

            let fallback_name = if file_path
                .file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.eq_ignore_ascii_case("SKILL.md"))
                .unwrap_or(false)
            {
                file_path
                    .parent()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
            } else {
                file_path.file_stem().and_then(|n| n.to_str())
            }
            .unwrap_or("unnamed-skill")
            .to_string();

            let name = meta.name.unwrap_or(fallback_name);
            let kind = meta
                .kind
                .unwrap_or_else(|| infer_kind_from_path(&vault_root, &file_path).to_string());
            let description = meta
                .description
                .unwrap_or_else(|| format!("{} from {}", kind, vault_root.display()));
            let est_tokens = (raw.len() / 4).max(16);
            let sha256 = sha256_short(&raw);
            let id = format!("{}:{}", name, &sha256[..6]);
            if !seen_ids.insert(id.clone()) {
                continue;
            }

            let mut aliases = meta.aliases;
            for def_alias in default_aliases_for_name(&name) {
                if !aliases.iter().any(|a| a.eq_ignore_ascii_case(def_alias)) {
                    aliases.push((*def_alias).to_string());
                }
            }
            if let Some(owner_aliases) = cfg.skill_aliases.get(&name).or_else(|| cfg.skill_aliases.get(&id)) {
                for a in owner_aliases {
                    if !aliases.iter().any(|x| x.eq_ignore_ascii_case(a)) {
                        aliases.push(a.clone());
                    }
                }
            }

            entries.push(SkillIndexEntry {
                id,
                kind,
                name,
                aliases,
                description,
                tags: meta.tags,
                vault_path: vault_root.to_string_lossy().into_owned(),
                skill_path: canonical_str,
                est_tokens,
                sha256,
                source_kind: source_kind.to_string(),
                invocation: meta.invocation,
                gate: meta.gate,
                score: 1.0,
            });
        }
    }

    let _ = store.replace_skills_catalog(&entries);
    entries
}

pub fn read_cold_skill(
    store: &SqliteStore,
    id_or_name: &str,
    max_bytes: usize,
) -> Option<SkillDocument> {
    let entry = store.get_skill_by_id_or_name(id_or_name).or_else(|| {
        store
            .search_skills_fts(id_or_name, 1)
            .into_iter()
            .next()
    })?;
    let raw = fs::read_to_string(&entry.skill_path).ok()?;
    let limit = max_bytes.clamp(512, 65_536);
    let truncated = raw.len() > limit;
    let body_slice: String = raw.chars().take(limit).collect();
    let _ = store.log_skill_event(
        "read",
        Some(id_or_name),
        Some(&entry.id),
        Some(&entry.name),
    );
    Some(SkillDocument {
        entry,
        body: redact_secrets(&body_slice),
        truncated,
    })
}

pub fn builtin_prompt_templates() -> Vec<PromptTemplate> {
    vec![
        PromptTemplate {
            id: "architecture-first-plan".into(),
            title: "Architecture-First Build Plan".into(),
            category: "workflows".into(),
            description: "Design module boundaries, failure modes, and verification gate before modifying code.".into(),
            task_class: "research_plan".into(),
            required_capabilities: vec!["reasoning".into(), "orchestrator".into()],
            recommended_gate: "build".into(),
            variables: vec![
                PromptVariable {
                    name: "goal".into(),
                    description: "Feature or system objective to architect".into(),
                    required: true,
                    default_value: None,
                },
                PromptVariable {
                    name: "constraints".into(),
                    description: "Security, latency, or compatibility constraints".into(),
                    required: false,
                    default_value: Some("zero breaking API changes; preserve loopback auth".into()),
                },
            ],
            template: "Architect {{goal}} with explicit constraints: {{constraints}}.\nProduce: 1) interface boundaries, 2) data invariants, 3) step-by-step build & verification plan.".into(),
            source: "builtin".into(),
        },
        PromptTemplate {
            id: "parallel-fanout-audit".into(),
            title: "Parallel Multi-Angle Audit".into(),
            category: "swarm".into(),
            description: "Split a subsystem review into non-overlapping correctness, security, and test coverage checks.".into(),
            task_class: "security_audit".into(),
            required_capabilities: vec!["reasoning".into(), "coding".into()],
            recommended_gate: "test".into(),
            variables: vec![
                PromptVariable {
                    name: "target".into(),
                    description: "Module, directory, or crate to audit".into(),
                    required: true,
                    default_value: None,
                },
                PromptVariable {
                    name: "focus".into(),
                    description: "Primary risk surface".into(),
                    required: false,
                    default_value: Some("auth boundaries, error paths, and race conditions".into()),
                },
            ],
            template: "Audit {{target}} focusing on {{focus}}. Report concrete line-cited defects, minimal fixes, and exact regression tests.".into(),
            source: "builtin".into(),
        },
        PromptTemplate {
            id: "systematic-debug-bisect".into(),
            title: "Systematic Root-Cause Debug".into(),
            category: "debug".into(),
            description: "Reproduce deterministically, isolate the smallest failing invariant, and verify with a test gate.".into(),
            task_class: "debug_fix".into(),
            required_capabilities: vec!["coding".into(), "reasoning".into()],
            recommended_gate: "test".into(),
            variables: vec![
                PromptVariable {
                    name: "symptom".into(),
                    description: "Observed failure, panic, or test error".into(),
                    required: true,
                    default_value: None,
                },
                PromptVariable {
                    name: "scope".into(),
                    description: "Suspected subsystem or path globs".into(),
                    required: false,
                    default_value: Some("core/src/**".into()),
                },
            ],
            template: "Investigate symptom: {{symptom}} within {{scope}}.\n1) State reproduction hypothesis, 2) identify exact root cause, 3) patch cleanly, 4) confirm passing gate.".into(),
            source: "builtin".into(),
        },
        PromptTemplate {
            id: "security-gitleaks-review".into(),
            title: "Zero-Key-Leak & Auth Boundary Review".into(),
            category: "audit".into(),
            description: "Read-only security audit ensuring secrets never enter logs, snapshots, or untrusted configs.".into(),
            task_class: "security_audit".into(),
            required_capabilities: vec!["reasoning".into()],
            recommended_gate: "gitleaks".into(),
            variables: vec![
                PromptVariable {
                    name: "surface".into(),
                    description: "Endpoint, secret loader, or client integration".into(),
                    required: true,
                    default_value: None,
                },
            ],
            template: "Perform read-only security review of {{surface}}. Verify secret redaction, bearer token checks, workspace trust enforcement, and zero secret serialization.".into(),
            source: "builtin".into(),
        },
        PromptTemplate {
            id: "code-migration-dag".into(),
            title: "DAG-Gated Refactor & Migration".into(),
            category: "refactor".into(),
            description: "Multi-wave migration pairing code generation nodes with automated build/test gate nodes.".into(),
            task_class: "engineering_build".into(),
            required_capabilities: vec!["coding".into(), "fast".into()],
            recommended_gate: "build".into(),
            variables: vec![
                PromptVariable {
                    name: "migration".into(),
                    description: "Source pattern to target pattern description".into(),
                    required: true,
                    default_value: None,
                },
                PromptVariable {
                    name: "files".into(),
                    description: "Target path glob".into(),
                    required: false,
                    default_value: Some("src/**".into()),
                },
            ],
            template: "Execute migration ({{migration}}) across {{files}}. Preserve backwards compatibility and verify compilation with zero warnings.".into(),
            source: "builtin".into(),
        },
        PromptTemplate {
            id: "test-hardening-sweep".into(),
            title: "Cross-Layer Test Hardening Sweep".into(),
            category: "workflows".into(),
            description: "Generate deterministic unit + integration tests covering boundary conditions and failure recovery.".into(),
            task_class: "engineering_build".into(),
            required_capabilities: vec!["coding".into()],
            recommended_gate: "test".into(),
            variables: vec![
                PromptVariable {
                    name: "component".into(),
                    description: "Component or module needing test coverage".into(),
                    required: true,
                    default_value: None,
                },
            ],
            template: "Write deterministic unit and integration tests for {{component}} covering happy paths, malformed inputs, auth failures, and timeout/429 recovery.".into(),
            source: "builtin".into(),
        },
        PromptTemplate {
            id: "pr-diff-review".into(),
            title: "Pre-Merge Diff & Gate Verification".into(),
            category: "audit".into(),
            description: "Inspect diffs for regressions, missing edge cases, and unverified documentation claims.".into(),
            task_class: "security_audit".into(),
            required_capabilities: vec!["reasoning".into()],
            recommended_gate: "test".into(),
            variables: vec![
                PromptVariable {
                    name: "branch".into(),
                    description: "Branch, commit range, or diff summary".into(),
                    required: false,
                    default_value: Some("HEAD~1..HEAD".into()),
                },
            ],
            template: "Review changes in {{branch}} for correctness, missing tests, and accuracy against claimed behavior. Flag any dead handlers or unverified code paths.".into(),
            source: "builtin".into(),
        },
        PromptTemplate {
            id: "hermes-skill-distill".into(),
            title: "Hermes Post-Run Skill Distillation".into(),
            category: "swarm".into(),
            description: "Distill a recurring failure or multi-step fix into a compact cold SKILL.md entry.".into(),
            task_class: "research_plan".into(),
            required_capabilities: vec!["reasoning".into()],
            recommended_gate: "none".into(),
            variables: vec![
                PromptVariable {
                    name: "lesson".into(),
                    description: "Pattern, failure mode, or command sequence to capture".into(),
                    required: true,
                    default_value: None,
                },
            ],
            template: "Distill lesson ({{lesson}}) into a concise SKILL.md with frontmatter (`name`, `description`, `tags`), exact trigger criteria, and verification checklist under 150 lines.".into(),
            source: "builtin".into(),
        },
    ]
}

fn load_prompts_from_dir(dir: &Path, source: &str) -> Vec<PromptTemplate> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        if ext == "json" {
            if let Ok(mut tpl) = serde_json::from_str::<PromptTemplate>(&raw) {
                tpl.source = source.to_string();
                out.push(tpl);
            }
        } else if ext == "md" {
            let ParsedAssetMeta { name: fm_name, description: fm_desc, tags, body, .. } = parse_frontmatter(&raw);
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("custom-prompt")
                .to_string();
            let id = fm_name.clone().unwrap_or_else(|| stem.clone());
            out.push(PromptTemplate {
                id: id.clone(),
                title: fm_name.unwrap_or(stem),
                category: tags.first().cloned().unwrap_or_else(|| "custom".into()),
                description: fm_desc.unwrap_or_else(|| "Custom user prompt template".into()),
                task_class: "general_synthesis".into(),
                required_capabilities: Vec::new(),
                recommended_gate: "none".into(),
                variables: Vec::new(),
                template: body,
                source: source.to_string(),
            });
        }
    }
    out
}

pub fn list_prompts(
    cfg: &Config,
    trusted_cwd: Option<&Path>,
    category: Option<&str>,
    query: Option<&str>,
) -> Vec<PromptTemplate> {
    let mut all = builtin_prompt_templates();
    let user_dir = lingonberry_home().join("prompts");
    all.extend(load_prompts_from_dir(&user_dir, "user"));
    for extra in &cfg.prompt_library_paths {
        all.extend(load_prompts_from_dir(Path::new(extra), "user"));
    }
    if let Some(cwd) = trusted_cwd {
        all.extend(load_prompts_from_dir(&cwd.join(".lingonberry").join("prompts"), "workspace"));
    }

    let cat_filter = category.map(|c| c.trim().to_ascii_lowercase()).filter(|c| !c.is_empty() && c != "all");
    let q_filter = query.map(|q| q.trim().to_ascii_lowercase()).filter(|q| !q.is_empty());

    all.into_iter()
        .filter(|tpl| {
            if let Some(ref cat) = cat_filter {
                if tpl.category.to_ascii_lowercase() != *cat {
                    return false;
                }
            }
            if let Some(ref q) = q_filter {
                let hay = format!(
                    "{} {} {} {}",
                    tpl.id.to_ascii_lowercase(),
                    tpl.title.to_ascii_lowercase(),
                    tpl.description.to_ascii_lowercase(),
                    tpl.category.to_ascii_lowercase()
                );
                if !hay.contains(q.as_str()) {
                    return false;
                }
            }
            true
        })
        .collect()
}

pub fn render_prompt_template(
    id: &str,
    vars: &BTreeMap<String, String>,
    cfg: &Config,
    trusted_cwd: Option<&Path>,
) -> Option<RenderedPrompt> {
    let tpl = list_prompts(cfg, trusted_cwd, None, None)
        .into_iter()
        .find(|p| p.id == id)?;

    let mut rendered = tpl.template.clone();
    let mut missing = Vec::new();
    for var in &tpl.variables {
        let placeholder = format!("{{{{{}}}}}", var.name);
        let value = vars
            .get(&var.name)
            .map(String::as_str)
            .filter(|s| !s.trim().is_empty())
            .or(var.default_value.as_deref());
        match value {
            Some(v) => rendered = rendered.replace(&placeholder, v),
            None if var.required => missing.push(var.name.clone()),
            None => rendered = rendered.replace(&placeholder, ""),
        }
    }
    for (k, v) in vars {
        let placeholder = format!("{{{{{k}}}}}");
        rendered = rendered.replace(&placeholder, v);
    }

    Some(RenderedPrompt {
        template_id: tpl.id,
        title: tpl.title,
        task_class: tpl.task_class,
        recommended_gate: tpl.recommended_gate,
        required_capabilities: tpl.required_capabilities,
        rendered_prompt: redact_secrets(&rendered),
        missing_variables: missing,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexes_cold_skills_without_bloating_and_reads_on_demand() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = tmp.path().join("huge-cold-vault");
        let skill_dir = vault.join("rust-async-tuning");
        fs::create_dir_all(&skill_dir).unwrap();
        fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: rust-async-tuning\ndescription: Diagnose tokio mutex contention and blocking executors\ntags: [rust, tokio, perf]\n---\n# Detailed Runbook\nNever hold std::sync::Mutex across .await.\n",
        )
        .unwrap();

        let mut cfg = Config::default();
        cfg.skill_vault_paths = vec![vault.to_string_lossy().into_owned()];
        cfg.user_asset_roots = Vec::new(); // keep the real home directory out of the test
        let disc = DiscoveryData {
            agents: vec![],
            keys: BTreeMap::new(),
            providers: BTreeMap::new(),
            library_dirs: vec![],
            ssh_hosts: vec![],
            git_projects: vec![],
            browsers: vec![],
            stores: vec![],
            keychain_slots: vec![],
        };
        let store = SqliteStore::open_in_memory().unwrap();
        let indexed = index_skill_catalog_with_archive(&cfg, &disc, None, &store, &tmp.path().join("no-archive"));
        assert_eq!(indexed.len(), 1);
        assert_eq!(indexed[0].source_kind, "cold_vault");

        let hits = store.search_skills_fts("tokio mutex contention", 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "rust-async-tuning");

        let doc = read_cold_skill(&store, "rust-async-tuning", 4096).unwrap();
        assert!(doc.body.contains("Never hold std::sync::Mutex across .await"));
    }

    #[test]
    fn prompt_library_renders_variables_and_flags_missing() {
        let cfg = Config::default();
        let mut vars = BTreeMap::new();
        vars.insert("target".into(), "core/src/env_scope.rs".into());
        let ok = render_prompt_template("parallel-fanout-audit", &vars, &cfg, None).unwrap();
        assert!(ok.missing_variables.is_empty());
        assert!(ok.rendered_prompt.contains("core/src/env_scope.rs"));

        let missing = render_prompt_template("parallel-fanout-audit", &BTreeMap::new(), &cfg, None).unwrap();
        assert_eq!(missing.missing_variables, vec!["target".to_string()]);
    }
}
