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
pub(crate) struct ParsedAssetMeta {
    kind: Option<String>,
    pub(crate) name: Option<String>,
    pub(crate) description: Option<String>,
    use_case: Option<String>,
    pub(crate) aliases: Vec<String>,
    pub(crate) tags: Vec<String>,
    pub(crate) negative_triggers: Vec<String>,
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

struct BlockScalarState {
    is_folded: bool,
    key_indent: usize,
    content_indent: Option<usize>,
    lines: Vec<String>,
}

fn parse_block_scalar_header(rhs: &str) -> Option<bool> {
    let trimmed = rhs.trim();
    let first = trimmed.chars().next()?;
    if first != '>' && first != '|' {
        return None;
    }
    let is_folded = first == '>';
    let rest = &trimmed[first.len_utf8()..];
    let (spec, tail) = match rest.find(|c: char| c.is_whitespace()) {
        Some(idx) => (&rest[..idx], rest[idx..].trim_start()),
        None => (rest, ""),
    };
    let mut chomp_count = 0usize;
    for ch in spec.chars() {
        if matches!(ch, '+' | '-') {
            chomp_count += 1;
            if chomp_count > 1 {
                return None;
            }
        } else if !ch.is_ascii_digit() {
            return None;
        }
    }
    if !tail.is_empty() && !tail.starts_with('#') {
        return None;
    }
    Some(is_folded)
}

fn finalize_block_scalar(lines: Vec<String>, is_folded: bool) -> Option<String> {
    let mut start = 0usize;
    while start < lines.len() && lines[start].trim().is_empty() {
        start += 1;
    }
    let mut end = lines.len();
    while end > start && lines[end - 1].trim().is_empty() {
        end -= 1;
    }
    let slice = &lines[start..end];
    if slice.is_empty() {
        return None;
    }
    let joined = if is_folded {
        let mut paragraphs: Vec<String> = Vec::new();
        let mut current: Vec<String> = Vec::new();
        for line in slice {
            if line.trim().is_empty() {
                if !current.is_empty() {
                    paragraphs.push(current.join(" "));
                    current.clear();
                }
            } else {
                current.push(line.trim().to_string());
            }
        }
        if !current.is_empty() {
            paragraphs.push(current.join(" "));
        }
        paragraphs.join("\n")
    } else {
        slice.join("\n").trim().to_string()
    };
    if joined.is_empty() {
        None
    } else {
        Some(joined)
    }
}

pub(crate) fn parse_frontmatter(raw: &str) -> ParsedAssetMeta {
    let mut meta = ParsedAssetMeta::default();
    let mut body = raw;

    if let Some(after) = raw.strip_prefix("---\n").or_else(|| raw.strip_prefix("---\r\n")) {
        if let Some(end) = after.find("\n---") {
            let header = &after[..end];
            body = after[end + 4..].trim_start();
            let mut active_list: Option<&'static str> = None;
            let mut active_block: Option<BlockScalarState> = None;

            for line in header.lines() {
                let indent = line.bytes().take_while(|b| *b == b' ' || *b == b'\t').count();
                let trimmed = line.trim();

                if let Some(block) = active_block.as_mut() {
                    if trimmed.is_empty() {
                        block.lines.push(String::new());
                        continue;
                    }
                    if indent > block.key_indent {
                        let content_indent = *block.content_indent.get_or_insert(indent);
                        let strip_n = indent.min(content_indent);
                        block.lines.push(line[strip_n..].to_string());
                        continue;
                    }
                    if let Some(finished) = active_block.take() {
                        if let Some(desc) = finalize_block_scalar(finished.lines, finished.is_folded) {
                            meta.description = Some(desc);
                        }
                    }
                }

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
                            Some("negative_triggers") => {
                                if !meta
                                    .negative_triggers
                                    .iter()
                                    .any(|e| e.eq_ignore_ascii_case(clean))
                                {
                                    meta.negative_triggers.push(clean.to_string());
                                }
                            }
                            _ => {}
                        }
                    }
                    continue;
                }

                active_list = None;
                if indent != 0 {
                    continue;
                }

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
                    if let Some(is_folded) = parse_block_scalar_header(v) {
                        active_block = Some(BlockScalarState {
                            is_folded,
                            key_indent: indent,
                            content_indent: None,
                            lines: Vec::new(),
                        });
                    } else {
                        let val = v.trim().trim_matches('"').trim_matches('\'');
                        if !val.is_empty() {
                            meta.description = Some(val.to_string());
                        }
                    }
                } else if let Some(v) = trimmed
                    .strip_prefix("use_case:")
                    .or_else(|| trimmed.strip_prefix("when_to_use:"))
                {
                    let val = v.trim().trim_matches('"').trim_matches('\'');
                    if !val.is_empty() {
                        meta.use_case = Some(val.to_string());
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
                } else if let Some(v) = trimmed
                    .strip_prefix("aliases:")
                    .or_else(|| trimmed.strip_prefix("triggers:"))
                {
                    if v.trim().is_empty() {
                        active_list = Some("aliases");
                    } else {
                        push_list_items(v, &mut meta.aliases);
                    }
                } else if let Some(v) = trimmed
                    .strip_prefix("negative_triggers:")
                    .or_else(|| trimmed.strip_prefix("anti_triggers:"))
                    .or_else(|| trimmed.strip_prefix("must_not:"))
                    .or_else(|| trimmed.strip_prefix("when_not_to_use:"))
                {
                    if v.trim().is_empty() {
                        active_list = Some("negative_triggers");
                    } else {
                        push_list_items(v, &mut meta.negative_triggers);
                    }
                }
            }

            if let Some(finished) = active_block.take() {
                if let Some(desc) = finalize_block_scalar(finished.lines, finished.is_folded) {
                    meta.description = Some(desc);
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
            "startup error",
            "state update",
        ],
        "architecture-first-build" => &[
            "architecture first",
            "modular build",
            "design boundaries",
            "refactor",
        ],
        "secure-review-constitution" => &[
            "security audit",
            "gitleaks",
            "auth review",
            "secret leak",
        ],
        "requesting-code-review" | "code-review" | "review" => &[
            "tear apart this pr",
            "review my changes",
            "review the diff",
            "what is wrong with this pr",
            "look for bugs in my code",
        ],
        "roast" | "critique" => &[
            "tear apart this plan",
            "tear apart",
            "find what kills it",
            "poke holes",
            "devil's advocate",
        ],
        "reproduce" => &["prove it", "is this really fixed", "reproduce the bug", "failing case"],
        "verification-before-completion" => &[
            "is it really done",
            "double check it works",
            "verify before claiming done",
            "before saying it is fixed",
            "verify the build",
        ],
        "founder-pricing" | "pricing-strategy" => &[
            "what price",
            "price to charge",
            "set a price",
        ],
        "test-driven-development" | "tdd-workflow" => &[
            "failing test first",
            "red green refactor",
            "write the test first",
        ],
        "frontend-design" | "impeccable" => &[
            "redesign the landing page",
            "looks generic",
            "design pass",
            "less generic",
            "typography and layout",
            "make the ui look better",
        ],
        "security-review" | "security-reviewer" | "security-gitleaks-audit" => &[
            "leaked api keys",
            "audit for secrets",
            "check for leaked keys",
        ],
        "deployment-patterns" => &["deploy to vercel", "ci cd pipeline", "health check after deploy"],
        "pdf" | "pdf-processing" => &["extract tables from pdf", "invoice pdf", "fill pdf form"],
        "slovak-writing" => &["native slovak", "in slovak", "slovak copy"],
        "last30days" => &["last month", "what did people say", "recent discussion about"],
        "unslop" | "li-human" | "writing-quality" => &[
            "ai sounding phrases",
            "sounds like ai",
            "remove ai tone",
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

/// A directory named *.off is how a client user disables assets.
pub(crate) fn is_disabled_asset_path(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "off")
}

/// Directories that must never be descended into for skill discovery:
/// `backups/*` and translated-docs locales like `docs/ja-JP/`, `docs/es/`.
fn is_skipped_asset_dir(path: &Path) -> bool {
    let name = match path.file_name().and_then(|n| n.to_str()) {
        Some(n) => n,
        None => return false,
    };
    if name.eq_ignore_ascii_case("backups") {
        return true;
    }
    if is_locale_dir(name) && path_has_component(path, "docs") {
        return true;
    }
    false
}

/// Matches language tags such as "es", "ja", "ja-JP", "pt-BR".
fn is_locale_dir(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.len() != 2 && bytes.len() != 5 {
        return false;
    }
    if !bytes[0].is_ascii_lowercase() || !bytes[1].is_ascii_lowercase() {
        return false;
    }
    if bytes.len() == 2 {
        return true;
    }
    bytes[2] == b'-' && bytes[3].is_ascii_uppercase() && bytes[4].is_ascii_uppercase()
}

fn path_has_component(path: &Path, wanted: &str) -> bool {
    let wanted = wanted.to_ascii_lowercase();
    path.components().any(|c| {
        if let std::path::Component::Normal(s) = c {
            s.to_string_lossy().to_ascii_lowercase() == wanted
        } else {
            false
        }
    })
}

fn collect_skill_files(root: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    collect_skill_files_with_policy(root, depth, out, false)
}

fn collect_skill_files_with_policy(
    root: &Path,
    depth: usize,
    out: &mut Vec<PathBuf>,
    allow_off_root: bool,
) {
    if depth > 6 || !root.exists() || (is_disabled_asset_path(root) && !allow_off_root) {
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
            if is_skipped_asset_dir(&path) {
                continue;
            }
            let skill_md = path.join("SKILL.md");
            if skill_md.is_file() {
                out.push(skill_md);
            } else {
                collect_skill_files_with_policy(&path, depth + 1, out, false);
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
    let use_case = val
        .get("use_case")
        .or_else(|| val.get("when_to_use"))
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
    let negative_triggers = val
        .get("negative_triggers")
        .or_else(|| val.get("anti_triggers"))
        .or_else(|| val.get("must_not"))
        .or_else(|| val.get("when_not_to_use"))
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let invocation = val.get("invocation").and_then(|v| v.as_str()).map(str::to_string);
    let gate = val.get("gate").and_then(|v| v.as_str()).map(str::to_string);
    Some(ParsedAssetMeta {
        kind,
        name: Some(name),
        description,
        use_case,
        aliases,
        tags,
        negative_triggers,
        invocation,
        gate,
        body: raw.to_string(),
    })
}

fn parse_sibling_contract_yaml(file_path: &Path, asset_name: &str) -> Option<(Option<String>, Vec<String>)> {
    let parent = file_path.parent()?;
    let stem = file_path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let candidates = [
        parent.join(format!("{stem}.contract.yaml")),
        parent.join("contract.yaml"),
    ];
    for cpath in candidates {
        let Ok(raw) = fs::read_to_string(&cpath) else {
            continue;
        };
        let mut contract_name: Option<String> = None;
        let mut use_case: Option<String> = None;
        let mut must_not: Vec<String> = Vec::new();
        let mut active_list: Option<&'static str> = None;
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some(item) = trimmed.strip_prefix("- ") {
                if active_list == Some("must_not") {
                    let clean = item.trim().trim_matches('"').trim_matches('\'');
                    if !clean.is_empty() && !must_not.iter().any(|x| x.eq_ignore_ascii_case(clean)) {
                        must_not.push(clean.to_string());
                    }
                }
                continue;
            }
            active_list = None;
            if let Some(v) = trimmed.strip_prefix("name:") {
                let val = v.trim().trim_matches('"').trim_matches('\'');
                if !val.is_empty() {
                    contract_name = Some(val.to_string());
                }
            } else if let Some(v) = trimmed.strip_prefix("use_case:") {
                let val = v.trim().trim_matches('"').trim_matches('\'');
                if !val.is_empty() {
                    use_case = Some(val.to_string());
                }
            } else if let Some(v) = trimmed
                .strip_prefix("must_not:")
                .or_else(|| trimmed.strip_prefix("negative_triggers:"))
            {
                if v.trim().is_empty() {
                    active_list = Some("must_not");
                } else {
                    push_list_items(v, &mut must_not);
                }
            }
        }
        // Only apply a shared parent contract.yaml if it matches this asset's name (or SKILL.md folder).
        let is_skill_dir = file_path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.eq_ignore_ascii_case("SKILL.md"))
            .unwrap_or(false);
        if let Some(ref cname) = contract_name {
            if !is_skill_dir && !cname.eq_ignore_ascii_case(asset_name) {
                continue;
            }
        } else if !is_skill_dir {
            continue;
        }
        return Some((use_case, must_not));
    }
    None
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
    let mut roots: Vec<(PathBuf, &str, bool)> = Vec::new();
    for vault in &cfg.skill_vault_paths {
        let p = expand_tilde(vault);
        if p.exists() {
            roots.push((p, "cold_vault", false));
        }
    }
    if let Some(cwd) = trusted_cwd {
        for sub in ["skills", "commands", "hooks", "loops", "agents"] {
            let local_dir = cwd.join(".lingonberry").join(sub);
            if local_dir.exists() {
                roots.push((local_dir, "workspace", false));
            }
        }
        for sub in ["skills", "commands", "agents"] {
            let local_claude = cwd.join(".claude").join(sub);
            if local_claude.exists() {
                roots.push((local_claude, "workspace", false));
            }
        }
        let local_agents_skills = cwd.join(".agents").join("skills");
        if local_agents_skills.exists() {
            roots.push((local_agents_skills, "workspace", false));
        }
    }
    for root in &cfg.user_asset_roots {
        let p = expand_tilde(root);
        if p.exists() {
            roots.push((p, "global", true));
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
            roots.push((p, kind, false));
        }
    }
    if cold_archive_root.exists() {
        roots.push((cold_archive_root.to_path_buf(), "cold_archive", false));
    }

    let mut seen_paths = BTreeSet::new();
    let mut seen_ids = BTreeSet::new();
    let mut entries = Vec::new();
    for (vault_root, source_kind, allow_off_root) in roots {
        let mut files = Vec::new();
        collect_skill_files_with_policy(&vault_root, 0, &mut files, allow_off_root);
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

            let (contract_use_case, contract_must_not) =
                parse_sibling_contract_yaml(&file_path, &name).unwrap_or((None, Vec::new()));
            let use_case = meta.use_case.or(contract_use_case);
            let mut negative_triggers = meta.negative_triggers;
            for neg in contract_must_not {
                if !negative_triggers.iter().any(|x| x.eq_ignore_ascii_case(&neg)) {
                    negative_triggers.push(neg);
                }
            }

            entries.push(SkillIndexEntry {
                id,
                kind,
                name,
                aliases,
                description,
                tags: meta.tags,
                negative_triggers,
                use_case,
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

fn max_dir_mtime_secs(root: &Path, depth: usize) -> f64 {
    if depth > 5 || !root.exists() {
        return 0.0;
    }
    let mut best = fs::metadata(root)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                best = best.max(max_dir_mtime_secs(&p, depth + 1));
            } else if let Ok(mt) = entry.metadata().and_then(|m| m.modified()) {
                if let Ok(d) = mt.duration_since(std::time::UNIX_EPOCH) {
                    best = best.max(d.as_secs_f64());
                }
            }
        }
    }
    best
}

/// Refreshes the SQLite catalog when empty or when any configured asset root has newer mtime
/// than the last recorded catalog sync (or when workspace trust brings new local assets).
pub async fn refresh_skill_catalog_if_stale(
    cfg: &Config,
    disc: &DiscoveryData,
    trusted_cwd: Option<&Path>,
    store: &SqliteStore,
) {
    let needs_index = store.count_skills() == 0
        || {
            let last_sync = store.skills_catalog_sync_ts().unwrap_or(0.0);
            let mut roots: Vec<PathBuf> = cfg
                .skill_vault_paths
                .iter()
                .chain(cfg.user_asset_roots.iter())
                .map(|p| expand_tilde(p))
                .collect();
            for lib in &disc.library_dirs {
                roots.push(PathBuf::from(lib));
            }
            if let Some(cwd) = trusted_cwd {
                roots.push(cwd.join(".lingonberry"));
                roots.push(cwd.join(".claude"));
                roots.push(cwd.join(".agents").join("skills"));
            }
            roots.push(archive_skills_root());

            let latest_mtime = roots
                .iter()
                .filter(|r| r.exists())
                .map(|r| max_dir_mtime_secs(r, 0))
                .fold(0.0f64, f64::max);

            latest_mtime > last_sync + 0.05
        };

    if !needs_index {
        return;
    }
    let _ = index_skill_catalog(cfg, disc, trusted_cwd, store);

    // Embed what the refresh added. This sits on the `brief` path, so it is bounded:
    // finished batches are kept, and `skills index` embeds whatever is left.
    if cfg.smart_select {
        if let Some(nim) = crate::smart::Nim::from_env() {
            let _ = tokio::time::timeout(
                std::time::Duration::from_secs(2),
                crate::smart::index_vectors(&nim, store),
            )
            .await;
        }
    }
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

    #[test]
    fn parses_multiline_folded_and_literal_block_scalar_descriptions() {
        let folded = parse_frontmatter(
            "---\nname: swiftui-menubar\ndescription: >\n  Build native macOS menu bar apps\n  with MenuBarExtra and NSPopover.\n\n  Also handle codesigning.\ntags: [swiftui, macos]\n---\nBody line\n",
        );
        assert_eq!(
            folded.description.as_deref(),
            Some("Build native macOS menu bar apps with MenuBarExtra and NSPopover.\nAlso handle codesigning.")
        );
        assert_eq!(folded.tags, vec!["swiftui", "macos"]);

        let literal = parse_frontmatter(
            "---\nname: pg-tuning\ndescription: |-\n  Run EXPLAIN ANALYZE.\n  Check sequential scans.\naliases:\n  - slow query\n---\nBody\n",
        );
        assert_eq!(
            literal.description.as_deref(),
            Some("Run EXPLAIN ANALYZE.\nCheck sequential scans.")
        );
        assert_eq!(literal.aliases, vec!["slow query"]);

        let trailing = parse_frontmatter(
            "---\nname: tail-desc\ndescription: >-\n  Last key before closing fence.\n---\nBody\n",
        );
        assert_eq!(
            trailing.description.as_deref(),
            Some("Last key before closing fence.")
        );

        let empty_block = parse_frontmatter(
            "---\nname: empty-block\ndescription: >\ntags: [one]\n---\nFirst body fallback line.\n",
        );
        assert_eq!(
            empty_block.description.as_deref(),
            Some("First body fallback line.")
        );

        let nested = parse_frontmatter(
            "---\nname: top-skill\ndescription: Top description\nmetadata:\n  name: inner\n  description: Inner description\n---\nBody\n",
        );
        assert_eq!(nested.name.as_deref(), Some("top-skill"));
        assert_eq!(nested.description.as_deref(), Some("Top description"));
    }

    #[test]
    fn collect_skill_files_finds_nested_commands_and_hooks() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = tmp.path().join("vault");
        let cmd_root = vault.join("commands");
        let cmd_nested = cmd_root.join("git");
        let hook_root = vault.join("hooks");
        let hook_nested = hook_root.join("security");
        fs::create_dir_all(&cmd_nested).unwrap();
        fs::create_dir_all(&hook_nested).unwrap();

        let cmd_top = cmd_root.join("deploy.md");
        let cmd_sub = cmd_nested.join("ship-pr.md");
        let hook_top = hook_root.join("lint.json");
        let hook_sub = hook_nested.join("secret-guard.json");

        fs::write(
            &cmd_top,
            "---\nname: deploy-release\ndescription: Deploy release artifacts safely\n---\nBody\n",
        )
        .unwrap();
        fs::write(
            &cmd_sub,
            "---\nname: ship-pr\ndescription: Stage commit and push pull request\n---\nBody\n",
        )
        .unwrap();
        fs::write(
            &hook_top,
            r#"{"name":"post-edit-lint","description":"Run incremental lint after edits"}"#,
        )
        .unwrap();
        fs::write(
            &hook_sub,
            r#"{"name":"secret-guard","description":"Block leaked keys before commit"}"#,
        )
        .unwrap();

        let mut files = Vec::new();
        collect_skill_files(&vault, 0, &mut files);
        files.sort();
        let mut expected = vec![cmd_top, cmd_sub, hook_top, hook_sub];
        expected.sort();
        assert_eq!(files, expected);

        let mut cfg = Config::default();
        cfg.skill_vault_paths = vec![vault.to_string_lossy().into_owned()];
        cfg.user_asset_roots = Vec::new();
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
        assert_eq!(indexed.len(), 4);
        assert!(indexed.iter().any(|e| e.name == "deploy-release" && e.kind == "command"));
        assert!(indexed.iter().any(|e| e.name == "ship-pr" && e.kind == "command"));
        assert!(indexed.iter().any(|e| e.name == "post-edit-lint" && e.kind == "hook"));
        assert!(indexed.iter().any(|e| e.name == "secret-guard" && e.kind == "hook"));
    }

    #[test]
    fn configured_off_root_is_indexed_but_nested_off_is_not() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("skills.off");
        for (dir, name) in [("kept", "kept-skill"), ("old.off/gone", "gone-skill")] {
            fs::create_dir_all(root.join(dir)).unwrap();
            fs::write(root.join(dir).join("SKILL.md"), format!("---\nname: {name}\ndescription: d\n---\n")).unwrap();
        }
        let mut cfg = crate::config::Config::default();
        cfg.user_asset_roots = vec![root.to_string_lossy().into_owned()];
        let store = SqliteStore::open_in_memory().unwrap();
        let disc = crate::discovery::scan_discovery();
        let indexed = index_skill_catalog_with_archive(&cfg, &disc, None, &store, &tmp.path().join("no-archive"));
        assert!(indexed.iter().any(|e| e.name == "kept-skill"), "configured .off root must be indexed");
        assert!(!indexed.iter().any(|e| e.name == "gone-skill"), "nested .off stays disabled");
    }

    #[test]
    fn disabled_off_directories_are_not_indexed() {
        let tmp = tempfile::tempdir().unwrap();
        for dir in ["agents", "agents.off"] {
            fs::create_dir(tmp.path().join(dir)).unwrap();
            fs::write(tmp.path().join(dir).join("coach.md"), "# coach").unwrap();
        }
        let mut files = Vec::new();
        super::collect_skill_files(tmp.path(), 0, &mut files);
        super::collect_skill_files(&tmp.path().join("agents"), 0, &mut files);
        super::collect_skill_files(&tmp.path().join("agents.off"), 0, &mut files);
        assert!(!files.is_empty());
        assert!(files.iter().all(|f| !f.to_string_lossy().contains(".off")), "{files:?}");
    }

    #[test]
    fn translated_docs_and_backups_are_not_indexed() {
        let tmp = tempfile::tempdir().unwrap();
        let keep = ["plugin/skills/a", "plugin/docs/guides/b"];
        let skip = ["plugin/docs/ja-JP/skills/c", "plugin/docs/es/skills/d", "backups/dedupe-1/e"];
        for dir in keep.iter().chain(skip.iter()) {
            fs::create_dir_all(tmp.path().join(dir)).unwrap();
            fs::write(tmp.path().join(dir).join("SKILL.md"), "# s").unwrap();
        }
        let mut files = Vec::new();
        super::collect_skill_files(tmp.path(), 0, &mut files);
        let found: Vec<String> = files.iter().map(|f| f.to_string_lossy().into_owned()).collect();
        for dir in keep {
            assert!(found.iter().any(|f| f.contains(dir)), "missing {dir}: {found:?}");
        }
        for dir in skip {
            assert!(!found.iter().any(|f| f.contains(dir)), "indexed {dir}: {found:?}");
        }
    }

    #[tokio::test]
    async fn refresh_skill_catalog_embeds_new_assets_when_smart_select_enabled() {
        use axum::{routing::post, Json, Router};

        let tmp = tempfile::tempdir().unwrap();
        let vault = tmp.path().join("vault");
        fs::create_dir_all(&vault).unwrap();
        fs::write(
            vault.join("fix-flaky-tests.md"),
            "---\nname: fix-flaky-tests\ndescription: Diagnose and repair flaky sqlite concurrency tests\ntags: [sqlite, testing]\n---\nBody\n",
        )
        .unwrap();

        // Fake NIM embedding endpoint.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new().route(
            "/embeddings",
            post(|Json(b): Json<serde_json::Value>| async move {
                let n = b["input"].as_array().map_or(0, |a| a.len());
                let data: Vec<serde_json::Value> =
                    (0..n).map(|_| serde_json::json!({"embedding": [0.5, 0.5]})).collect();
                Json(serde_json::json!({ "data": data }))
            }),
        );
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        std::env::set_var("LINGONBERRY_NIM_BASE_URL", &base);
        std::env::set_var("NIM_1", "test-key");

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

        // smart_select on: refresh indexes the new asset and embeds it.
        let mut cfg = Config::default();
        cfg.smart_select = true;
        cfg.skill_vault_paths = vec![vault.to_string_lossy().into_owned()];
        cfg.user_asset_roots = Vec::new();
        let store = SqliteStore::open_in_memory().unwrap();
        assert!(store.asset_vectors().is_empty());
        refresh_skill_catalog_if_stale(&cfg, &disc, None, &store).await;
        assert!(!store.asset_vectors().is_empty(), "assets added by the refresh must be embedded");

        let count = store.asset_vectors().len();
        refresh_skill_catalog_if_stale(&cfg, &disc, None, &store).await;
        assert_eq!(
            store.asset_vectors().len(),
            count,
            "re-refresh does not duplicate embeddings"
        );

        // smart_select off: catalog is indexed but nothing is embedded.
        let mut cfg_off = cfg.clone();
        cfg_off.smart_select = false;
        let store_off = SqliteStore::open_in_memory().unwrap();
        refresh_skill_catalog_if_stale(&cfg_off, &disc, None, &store_off).await;
        assert_eq!(store_off.list_skills_catalog().len(), 1, "catalog still indexed");
        assert!(store_off.asset_vectors().is_empty(), "no embeddings without smart_select");

        std::env::remove_var("LINGONBERRY_NIM_BASE_URL");
        std::env::remove_var("NIM_1");
    }
}
