use crate::agents::build_brief_response_with_options;
use crate::config::{lingonberry_home, Config};
use crate::discovery::redact_secrets;
use crate::library::{expand_tilde, index_skill_catalog_with_archive};
use crate::storage::SqliteStore;
use crate::types::{
    AlwaysLoadedFile, ArchiveApplyResult, ArchivedSkillRecord, CheckFinding, CheckReport,
    CheckSummary, DiscoveryData, RestoreSkillResult, SkillIndexEntry, SkillUsageStat,
};
use anyhow::{bail, Context, Result};
use chrono::Utc;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const BLOATED_BYTES_THRESHOLD: usize = 4096;
const OVERSIZED_SKILL_TOKENS: usize = 1000;

fn archive_root_in(home: &Path) -> PathBuf {
    home.join("archive")
}

fn archive_skills_dir_in(home: &Path) -> PathBuf {
    archive_root_in(home).join("skills")
}

fn manifest_path_in(home: &Path) -> PathBuf {
    archive_root_in(home).join("manifest.json")
}

fn sanitize_slug(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "skill".to_string()
    } else {
        trimmed.chars().take(48).collect()
    }
}

fn short_hash(input: &str) -> String {
    let mut h = Sha256::new();
    h.update(input.as_bytes());
    format!("{:x}", h.finalize()).chars().take(8).collect()
}

fn now_unix_f64() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn dir_or_file_bytes(path: &Path) -> usize {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len() as usize;
    }
    if meta.is_dir() {
        let mut total = 0usize;
        if let Ok(rd) = fs::read_dir(path) {
            for entry in rd.flatten() {
                total = total.saturating_add(dir_or_file_bytes(&entry.path()));
            }
        }
        return total;
    }
    0
}

fn load_archive_manifest(home: &Path) -> Vec<ArchivedSkillRecord> {
    let path = manifest_path_in(home);
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn save_archive_manifest(home: &Path, records: &[ArchivedSkillRecord]) -> Result<()> {
    let dir = archive_root_in(home);
    fs::create_dir_all(&dir)?;
    let path = manifest_path_in(home);
    let payload = serde_json::to_string_pretty(records)?;
    let tmp = dir.join(format!("manifest.{}.tmp", std::process::id()));
    fs::write(&tmp, payload)?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let src_path = entry.path();
        let meta = fs::symlink_metadata(&src_path)?;
        if meta.file_type().is_symlink() {
            bail!(
                "refusing to archive/restore directory containing symlink: {}",
                src_path.display()
            );
        }
        let dst_path = dst.join(entry.file_name());
        if meta.is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else if meta.is_file() {
            fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

/// Move directory or file safely, falling back to verified recursive copy + delete across EXDEV mounts.
fn move_path_safe(src: &Path, dst: &Path) -> Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(err) => {
            let meta = fs::symlink_metadata(src)
                .with_context(|| format!("inspecting {} before fallback move ({err})", src.display()))?;
            if meta.file_type().is_symlink() {
                bail!("refusing to move symlink {}", src.display());
            }
            if meta.is_dir() {
                copy_dir_recursive(src, dst)?;
                fs::remove_dir_all(src)?;
            } else if meta.is_file() {
                fs::copy(src, dst)?;
                fs::remove_file(src)?;
            } else {
                bail!("unsupported file type at {}", src.display());
            }
            Ok(())
        }
    }
}

/// Canonicalized allowed skill/command/hook/agent root directories for path confinement.
/// Excludes mini-harness and the cold archive itself.
fn allowed_asset_roots(cfg: &Config, disc: &DiscoveryData, cwd: Option<&Path>) -> Vec<PathBuf> {
    let mut raw_roots: Vec<PathBuf> = Vec::new();
    for root in &cfg.user_asset_roots {
        raw_roots.push(expand_tilde(root));
    }
    for vault in &cfg.skill_vault_paths {
        raw_roots.push(expand_tilde(vault));
    }
    if let Some(ws) = cwd {
        for sub in ["skills", "commands", "hooks", "loops", "agents"] {
            raw_roots.push(ws.join(".lingonberry").join(sub));
        }
        for sub in ["skills", "commands", "agents"] {
            raw_roots.push(ws.join(".claude").join(sub));
        }
    }
    for lib in &disc.library_dirs {
        if !lib.contains("mini-harness") && !lib.contains(".lingonberry/harness") {
            raw_roots.push(PathBuf::from(lib));
        }
    }
    if let Some(home) = dirs::home_dir() {
        raw_roots.push(home.join(".claude/skills"));
        raw_roots.push(home.join(".claude/commands"));
        raw_roots.push(home.join(".claude/agents"));
        raw_roots.push(home.join(".codex/skills"));
        raw_roots.push(home.join(".config/opencode/skills"));
        raw_roots.push(home.join(".agent-skills"));
    }

    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for root in raw_roots {
        if let Ok(canon) = fs::canonicalize(&root) {
            let s = canon.to_string_lossy();
            if !s.contains("mini-harness") && !s.contains(".lingonberry/archive") && seen.insert(canon.clone()) {
                out.push(canon);
            }
        }
    }
    out
}

fn scan_always_loaded_files(cwd: Option<&Path>, include_global: bool) -> Vec<AlwaysLoadedFile> {
    let mut candidates: Vec<(String, PathBuf, &str)> = Vec::new();
    if let Some(ws) = cwd {
        for rel in [
            "AGENTS.md",
            "CLAUDE.md",
            ".claude/CLAUDE.md",
            ".cursorrules",
            ".windsurfrules",
            ".github/copilot-instructions.md",
        ] {
            candidates.push((rel.to_string(), ws.join(rel), "workspace"));
        }
    }
    if include_global {
        if let Some(home) = dirs::home_dir() {
            candidates.push(("~/.claude/CLAUDE.md".into(), home.join(".claude/CLAUDE.md"), "global"));
            candidates.push(("~/.codex/AGENTS.md".into(), home.join(".codex/AGENTS.md"), "global"));
            candidates.push((
                "~/.config/opencode/AGENTS.md".into(),
                home.join(".config/opencode/AGENTS.md"),
                "global",
            ));
        }
    }

    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (label, path, scope) in candidates {
        let Ok(canon) = fs::canonicalize(&path) else {
            continue;
        };
        if !canon.is_file() || !seen.insert(canon.clone()) {
            continue;
        }
        let bytes = fs::metadata(&canon).map(|m| m.len() as usize).unwrap_or(0);
        let est_tokens = (bytes / 4).max(1);
        out.push(AlwaysLoadedFile {
            name: label,
            path: canon.to_string_lossy().into_owned(),
            bytes,
            est_tokens,
            scope: scope.to_string(),
            bloated: bytes > BLOATED_BYTES_THRESHOLD,
        });
    }
    out
}

pub async fn run_check_audit(
    cfg: &Config,
    disc: &DiscoveryData,
    cwd: Option<&Path>,
    task: Option<&str>,
    stale_days: u64,
    store: &SqliteStore,
) -> CheckReport {
    run_check_audit_in(cfg, disc, cwd, task, stale_days, store, &lingonberry_home(), true).await
}

pub async fn run_check_audit_in(
    cfg: &Config,
    disc: &DiscoveryData,
    cwd: Option<&Path>,
    task: Option<&str>,
    stale_days: u64,
    store: &SqliteStore,
    home_dir: &Path,
    include_global_instructions: bool,
) -> CheckReport {
    let archive_dir = archive_skills_dir_in(home_dir);
    let _ = index_skill_catalog_with_archive(cfg, disc, cwd, store, &archive_dir);
    let catalog = store.list_skills_catalog();
    let (by_id, by_name) = store.skill_usage_rollup();
    let now = now_unix_f64();

    let scanned_path = cwd
        .map(|p| {
            fs::canonicalize(p)
                .unwrap_or_else(|_| p.to_path_buf())
                .to_string_lossy()
                .into_owned()
        })
        .unwrap_or_else(|| "global".to_string());

    let always_loaded_files = scan_always_loaded_files(cwd, include_global_instructions);
    let mut findings: Vec<CheckFinding> = Vec::new();

    for f in &always_loaded_files {
        if f.bloated {
            findings.push(CheckFinding {
                kind: "bloated_config".into(),
                severity: "warn".into(),
                name: f.name.clone(),
                path: f.path.clone(),
                bytes: f.bytes,
                est_tokens: f.est_tokens,
                days_unused: None,
                reason: format!(
                    "Always-loaded prompt file is {} bytes (~{} tokens); move detailed workflows into cold skills.",
                    f.bytes, f.est_tokens
                ),
                suggested_action: format!(
                    "Keep {} under 4 KB and query workflows via `lingonberry brief \"<task>\"`.",
                    f.name
                ),
            });
        }
    }

    // Group active entries by normalized lowercase name to identify duplicates
    let mut active_by_norm: BTreeMap<String, Vec<&SkillIndexEntry>> = BTreeMap::new();
    for entry in &catalog {
        if entry.source_kind != "cold_archive" {
            active_by_norm
                .entry(entry.name.to_ascii_lowercase())
                .or_default()
                .push(entry);
        }
    }
    let mut duplicate_ids: BTreeSet<String> = BTreeSet::new();
    for group in active_by_norm.values() {
        if group.len() > 1 {
            // Keep first (or workspace priority), mark remaining duplicates
            let mut sorted: Vec<&SkillIndexEntry> = group.clone();
            sorted.sort_by_key(|e| match e.source_kind.as_str() {
                "workspace" => 0,
                "mini_harness" => 1,
                "global" => 2,
                "cold_vault" => 3,
                _ => 4,
            });
            for dup in sorted.into_iter().skip(1) {
                duplicate_ids.insert(dup.id.clone());
            }
        }
    }

    let mut summary = CheckSummary {
        always_loaded_bytes: always_loaded_files.iter().map(|f| f.bytes).sum(),
        always_loaded_tokens: always_loaded_files.iter().map(|f| f.est_tokens).sum(),
        ..Default::default()
    };

    let mut archive_candidates: Vec<String> = Vec::new();
    let mut skill_stats: Vec<SkillUsageStat> = Vec::with_capacity(catalog.len());

    for entry in catalog {
        let p = Path::new(&entry.skill_path);
        let bytes = fs::metadata(p).map(|m| m.len() as usize).unwrap_or(entry.est_tokens * 4);
        let (suggested_count, read_count, last_used_at) = by_id
            .get(&entry.id)
            .or_else(|| by_name.get(&entry.name))
            .copied()
            .unwrap_or((0, 0, None));

        let days_since_use = if let Some(ts) = last_used_at {
            Some(((now - ts).max(0.0) / 86400.0).floor() as u64)
        } else {
            fs::metadata(p).ok().and_then(|m| {
                m.modified().ok().and_then(|mt| {
                    SystemTime::now()
                        .duration_since(mt)
                        .ok()
                        .map(|d| d.as_secs() / 86400)
                })
            })
        };

        let is_archive = entry.source_kind == "cold_archive";
        let is_mini = entry.source_kind == "mini_harness";
        let is_dup = duplicate_ids.contains(&entry.id);
        let is_oversized = !is_archive && (entry.est_tokens > OVERSIZED_SKILL_TOKENS || bytes > BLOATED_BYTES_THRESHOLD);
        let is_stale = !is_archive
            && !is_mini
            && read_count == 0
            && days_since_use.unwrap_or(0) >= stale_days;

        let status = if is_archive {
            summary.cold_archive_count += 1;
            "cold_archive"
        } else if is_dup {
            summary.active_skills_count += 1;
            summary.duplicate_count += 1;
            summary.reclaimable_bytes += bytes;
            summary.reclaimable_tokens += entry.est_tokens;
            archive_candidates.push(entry.name.clone());
            findings.push(CheckFinding {
                kind: "duplicate_trigger".into(),
                severity: "warn".into(),
                name: entry.name.clone(),
                path: entry.skill_path.clone(),
                bytes,
                est_tokens: entry.est_tokens,
                days_unused: days_since_use,
                reason: format!("Duplicate asset name '{}' across multiple vaults.", entry.name),
                suggested_action: format!("lingonberry check --apply --archive {}", entry.id),
            });
            "duplicate"
        } else if is_stale {
            summary.active_skills_count += 1;
            summary.stale_count += 1;
            summary.reclaimable_bytes += bytes;
            summary.reclaimable_tokens += entry.est_tokens;
            archive_candidates.push(entry.name.clone());
            findings.push(CheckFinding {
                kind: "stale_unused".into(),
                severity: "warn".into(),
                name: entry.name.clone(),
                path: entry.skill_path.clone(),
                bytes,
                est_tokens: entry.est_tokens,
                days_unused: days_since_use,
                reason: if suggested_count >= 3 {
                    format!(
                        "Suggested {suggested_count}x with 0 reads recorded ({} days old) — unbloat into cold archive.",
                        days_since_use.unwrap_or(0)
                    )
                } else {
                    format!(
                        "0 reads recorded; {} days old (suggested {}x).",
                        days_since_use.unwrap_or(0),
                        suggested_count
                    )
                },
                suggested_action: format!("lingonberry check --apply --archive {}", entry.name),
            });
            "stale_unused"
        } else if is_oversized {
            summary.active_skills_count += 1;
            summary.oversized_count += 1;
            findings.push(CheckFinding {
                kind: "oversized".into(),
                severity: "info".into(),
                name: entry.name.clone(),
                path: entry.skill_path.clone(),
                bytes,
                est_tokens: entry.est_tokens,
                days_unused: days_since_use,
                reason: format!(
                    "Large skill (~{} tokens, {} bytes); keep unloaded until selected via brief.",
                    entry.est_tokens, bytes
                ),
                suggested_action: format!("lingonberry skills read {} --max-bytes 4096", entry.name),
            });
            "oversized"
        } else {
            summary.active_skills_count += 1;
            "active"
        };

        skill_stats.push(SkillUsageStat {
            id: entry.id,
            name: entry.name,
            kind: entry.kind,
            source_kind: entry.source_kind,
            skill_path: entry.skill_path,
            est_tokens: entry.est_tokens,
            bytes,
            suggested_count,
            read_count,
            last_used_at,
            days_since_use,
            status: status.to_string(),
        });
    }

    // Sort skill_stats: actionable findings first, then lowest read count / oldest
    skill_stats.sort_by(|a, b| {
        let rank = |s: &str| match s {
            "duplicate" => 0,
            "stale_unused" => 1,
            "oversized" => 2,
            "active" => 3,
            "cold_archive" => 4,
            _ => 5,
        };
        rank(&a.status)
            .cmp(&rank(&b.status))
            .then_with(|| b.est_tokens.cmp(&a.est_tokens))
            .then_with(|| a.name.cmp(&b.name))
    });

    let brief = if let Some(t) = task.map(str::trim).filter(|s| !s.is_empty()) {
        Some(build_brief_response_with_options(t, false, cfg, store, cwd, false).await)
    } else {
        None
    };

    let mut suggested_commands = Vec::new();
    let mut uniq_arch = BTreeSet::new();
    let batch: Vec<String> = archive_candidates
        .into_iter()
        .filter(|n| uniq_arch.insert(n.clone()))
        .take(6)
        .collect();
    if !batch.is_empty() {
        let joined = batch
            .iter()
            .map(|n| format!("--archive {n}"))
            .collect::<Vec<_>>()
            .join(" ");
        suggested_commands.push(format!("lingonberry check --apply {joined}"));
    }
    if let Some(ref b) = brief {
        if let Some(top) = b.hits.first() {
            suggested_commands.push(format!("lingonberry skills read {}", top.name));
        }
    }

    let archived = load_archive_manifest(home_dir);
    if let Some(first_archived) = archived.first() {
        if suggested_commands.len() < 4 {
            suggested_commands.push(format!(
                "lingonberry check --restore {}",
                first_archived.name
            ));
        }
    }

    CheckReport {
        scanned_path,
        generated_at: Utc::now().to_rfc3339(),
        summary,
        always_loaded_files,
        findings,
        skill_stats,
        archived,
        suggested_commands,
        brief,
    }
}

fn resolve_move_unit(entry: &SkillIndexEntry, allowed_roots: &[PathBuf]) -> Result<(PathBuf, PathBuf)> {
    let raw_file = PathBuf::from(&entry.skill_path);
    let file_meta = fs::symlink_metadata(&raw_file)
        .with_context(|| format!("skill file missing: {}", raw_file.display()))?;
    if file_meta.file_type().is_symlink() {
        bail!("refusing to archive symlinked skill file {}", raw_file.display());
    }

    let candidate_unit = if raw_file
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.eq_ignore_ascii_case("SKILL.md"))
        .unwrap_or(false)
    {
        raw_file.parent().unwrap_or(&raw_file).to_path_buf()
    } else {
        raw_file.clone()
    };

    let unit_meta = fs::symlink_metadata(&candidate_unit)?;
    if unit_meta.file_type().is_symlink() {
        bail!("refusing to archive symlinked skill folder {}", candidate_unit.display());
    }

    let canon_unit = fs::canonicalize(&candidate_unit)?;
    for root in allowed_roots {
        if canon_unit.starts_with(root) && canon_unit != *root {
            return Ok((canon_unit, raw_file));
        }
    }
    bail!(
        "path '{}' is outside approved skill/command roots and cannot be moved",
        canon_unit.display()
    )
}

pub fn archive_skills_to_cold_vault(
    targets: &[String],
    cfg: &Config,
    disc: &DiscoveryData,
    cwd: Option<&Path>,
    store: &SqliteStore,
) -> Result<ArchiveApplyResult> {
    archive_skills_to_cold_vault_in(targets, cfg, disc, cwd, store, &lingonberry_home())
}

pub fn archive_skills_to_cold_vault_in(
    targets: &[String],
    cfg: &Config,
    disc: &DiscoveryData,
    cwd: Option<&Path>,
    store: &SqliteStore,
    home_dir: &Path,
) -> Result<ArchiveApplyResult> {
    let archive_skills = archive_skills_dir_in(home_dir);
    fs::create_dir_all(&archive_skills)?;
    let _ = index_skill_catalog_with_archive(cfg, disc, cwd, store, &archive_skills);
    let catalog = store.list_skills_catalog();
    let allowed = allowed_asset_roots(cfg, disc, cwd);
    let mut manifest = load_archive_manifest(home_dir);

    let mut archived = Vec::new();
    let mut skipped = Vec::new();

    for raw_target in targets {
        let target = raw_target.trim();
        if target.is_empty() {
            continue;
        }
        let matched = catalog.iter().find(|e| {
            e.source_kind != "cold_archive"
                && e.source_kind != "mini_harness"
                && (e.id == target || e.name.eq_ignore_ascii_case(target) || e.skill_path == target)
        });

        let Some(entry) = matched else {
            skipped.push(format!("{target} (not found or protected mini-harness)"));
            continue;
        };

        let Ok((move_unit, _skill_file)) = resolve_move_unit(entry, &allowed) else {
            skipped.push(format!("{target} (outside approved skill roots or symlink)"));
            continue;
        };

        let bytes = dir_or_file_bytes(&move_unit);
        let slug = sanitize_slug(&entry.name);
        let suffix = short_hash(&format!("{}:{}", entry.id, move_unit.display()));
        let dest = if move_unit.is_dir() {
            archive_skills.join(format!("{slug}-{suffix}"))
        } else {
            let ext = move_unit
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("md");
            archive_skills.join(format!("{slug}-{suffix}.{ext}"))
        };

        if dest.exists() {
            skipped.push(format!("{target} (archive destination already exists)"));
            continue;
        }

        if let Err(err) = move_path_safe(&move_unit, &dest) {
            skipped.push(format!("{target} ({err})"));
            continue;
        }

        let rec = ArchivedSkillRecord {
            id: entry.id.clone(),
            name: entry.name.clone(),
            original_path: move_unit.to_string_lossy().into_owned(),
            archive_path: dest.to_string_lossy().into_owned(),
            archived_at: Utc::now().to_rfc3339(),
            sha256: entry.sha256.clone(),
            est_tokens: entry.est_tokens,
            bytes,
        };
        manifest.push(rec.clone());
        archived.push(rec);
    }

    save_archive_manifest(home_dir, &manifest)?;
    let _ = index_skill_catalog_with_archive(cfg, disc, cwd, store, &archive_skills);

    // Build synchronous lightweight report from updated state
    let report = build_sync_check_report(cfg, disc, cwd, 30, store, home_dir, false);
    Ok(ArchiveApplyResult {
        ok: true,
        archived,
        skipped,
        report,
    })
}

pub fn restore_archived_skill(
    name_or_id: &str,
    cfg: &Config,
    disc: &DiscoveryData,
    cwd: Option<&Path>,
    store: &SqliteStore,
) -> Result<RestoreSkillResult> {
    restore_archived_skill_in(name_or_id, cfg, disc, cwd, store, &lingonberry_home())
}

pub fn restore_archived_skill_in(
    name_or_id: &str,
    cfg: &Config,
    disc: &DiscoveryData,
    cwd: Option<&Path>,
    store: &SqliteStore,
    home_dir: &Path,
) -> Result<RestoreSkillResult> {
    let target = name_or_id.trim();
    if target.is_empty() {
        bail!("skill id or name is required to restore");
    }

    let archive_skills = archive_skills_dir_in(home_dir);
    let canon_archive_root = fs::canonicalize(&archive_skills)
        .with_context(|| format!("archive directory does not exist: {}", archive_skills.display()))?;

    let mut manifest = load_archive_manifest(home_dir);
    let Some(pos) = manifest.iter().position(|r| {
        r.id == target || r.name.eq_ignore_ascii_case(target) || r.archive_path == target
    }) else {
        bail!("archived skill '{target}' not found in manifest");
    };

    let record = manifest[pos].clone();
    let archive_src = PathBuf::from(&record.archive_path);
    let meta = fs::symlink_metadata(&archive_src)
        .with_context(|| format!("archived path missing: {}", archive_src.display()))?;
    if meta.file_type().is_symlink() {
        bail!("refusing to restore symlinked archive entry");
    }
    let canon_src = fs::canonicalize(&archive_src)?;
    if !canon_src.starts_with(&canon_archive_root) || canon_src == canon_archive_root {
        bail!("archive entry escapes cold archive confinement");
    }

    let orig_dst = PathBuf::from(&record.original_path);
    if orig_dst.exists() {
        bail!("cannot restore: destination already exists at {}", orig_dst.display());
    }
    let Some(orig_parent) = orig_dst.parent() else {
        bail!("invalid original destination path");
    };
    fs::create_dir_all(orig_parent)?;
    let canon_parent = fs::canonicalize(orig_parent)?;
    let mut allowed = allowed_asset_roots(cfg, disc, cwd);
    // Allow restoring into the parent folder if it shares an allowed base or was directly captured under cwd
    let under_allowed = allowed
        .iter()
        .any(|r| canon_parent == *r || canon_parent.starts_with(r));
    if !under_allowed {
        // Check if parent path literally matches cwd/.claude/* or cwd/.lingonberry/*
        if let Some(ws) = cwd {
            if let Ok(canon_ws) = fs::canonicalize(ws) {
                if canon_parent.starts_with(&canon_ws) {
                    allowed.push(canon_parent.clone());
                }
            }
        }
    }
    if !allowed
        .iter()
        .any(|r| canon_parent == *r || canon_parent.starts_with(r))
    {
        bail!(
            "restore destination parent '{}' is outside approved skill roots",
            canon_parent.display()
        );
    }

    move_path_safe(&canon_src, &orig_dst)?;
    manifest.remove(pos);
    save_archive_manifest(home_dir, &manifest)?;
    let _ = index_skill_catalog_with_archive(cfg, disc, cwd, store, &archive_skills);

    let report = build_sync_check_report(cfg, disc, cwd, 30, store, home_dir, false);
    Ok(RestoreSkillResult {
        ok: true,
        restored: record,
        report,
    })
}

fn build_sync_check_report(
    cfg: &Config,
    disc: &DiscoveryData,
    cwd: Option<&Path>,
    stale_days: u64,
    store: &SqliteStore,
    home_dir: &Path,
    include_global_instructions: bool,
) -> CheckReport {
    let archive_dir = archive_skills_dir_in(home_dir);
    let _ = index_skill_catalog_with_archive(cfg, disc, cwd, store, &archive_dir);
    let catalog = store.list_skills_catalog();
    let (by_id, by_name) = store.skill_usage_rollup();
    let now = now_unix_f64();
    let always_loaded_files = scan_always_loaded_files(cwd, include_global_instructions);
    let mut findings = Vec::new();
    let mut summary = CheckSummary {
        always_loaded_bytes: always_loaded_files.iter().map(|f| f.bytes).sum(),
        always_loaded_tokens: always_loaded_files.iter().map(|f| f.est_tokens).sum(),
        ..Default::default()
    };
    let mut skill_stats = Vec::new();

    for entry in catalog {
        let p = Path::new(&entry.skill_path);
        let bytes = fs::metadata(p).map(|m| m.len() as usize).unwrap_or(entry.est_tokens * 4);
        let (suggested_count, read_count, last_used_at) = by_id
            .get(&entry.id)
            .or_else(|| by_name.get(&entry.name))
            .copied()
            .unwrap_or((0, 0, None));
        let days_since_use = last_used_at.map(|ts| ((now - ts).max(0.0) / 86400.0).floor() as u64);
        let status = if entry.source_kind == "cold_archive" {
            summary.cold_archive_count += 1;
            "cold_archive"
        } else if entry.source_kind != "mini_harness" && read_count == 0 && days_since_use.unwrap_or(0) >= stale_days {
            summary.active_skills_count += 1;
            summary.stale_count += 1;
            findings.push(CheckFinding {
                kind: "stale_unused".into(),
                severity: "warn".into(),
                name: entry.name.clone(),
                path: entry.skill_path.clone(),
                bytes,
                est_tokens: entry.est_tokens,
                days_unused: days_since_use,
                reason: "0 reads recorded.".into(),
                suggested_action: format!("lingonberry check --apply --archive {}", entry.name),
            });
            "stale_unused"
        } else {
            summary.active_skills_count += 1;
            "active"
        };
        skill_stats.push(SkillUsageStat {
            id: entry.id,
            name: entry.name,
            kind: entry.kind,
            source_kind: entry.source_kind,
            skill_path: entry.skill_path,
            est_tokens: entry.est_tokens,
            bytes,
            suggested_count,
            read_count,
            last_used_at,
            days_since_use,
            status: status.to_string(),
        });
    }

    CheckReport {
        scanned_path: cwd
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "global".into()),
        generated_at: Utc::now().to_rfc3339(),
        summary,
        always_loaded_files,
        findings,
        skill_stats,
        archived: load_archive_manifest(home_dir),
        suggested_commands: Vec::new(),
        brief: None,
    }
}

pub fn format_check_human_summary(report: &CheckReport) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "Lingonberry Check · {}\n",
        redact_secrets(&report.scanned_path)
    ));
    out.push_str(&format!(
        "Always-loaded prompts: {} B (~{} tok) | Active skills: {} | Cold vault archive: {}\n",
        report.summary.always_loaded_bytes,
        report.summary.always_loaded_tokens,
        report.summary.active_skills_count,
        report.summary.cold_archive_count
    ));
    out.push_str(&format!(
        "Findings: {} total ({} stale, {} oversized, {} duplicate) | Reclaimable: {} B (~{} tok)\n",
        report.findings.len(),
        report.summary.stale_count,
        report.summary.oversized_count,
        report.summary.duplicate_count,
        report.summary.reclaimable_bytes,
        report.summary.reclaimable_tokens
    ));
    for f in report.findings.iter().take(12) {
        let age = f
            .days_unused
            .map(|d| format!(" · {d}d unused"))
            .unwrap_or_default();
        out.push_str(&format!(
            "  - [{}] {} ({}, ~{} tok{}): {}\n",
            f.kind, f.name, f.severity, f.est_tokens, age, f.reason
        ));
    }
    if let Some(ref brief) = report.brief {
        out.push('\n');
        if brief.abstained || brief.hits.is_empty() {
            out.push_str(&format!("Task Brief ({}): abstained (no specialized skill needed)\n", brief.task));
        } else {
            out.push_str(&format!("Task Brief ({}) — top hits:\n", brief.task));
            for hit in &brief.hits {
                out.push_str(&format!(
                    "  * {} [{}] -> {}\n",
                    hit.name, hit.kind, hit.why
                ));
            }
        }
    }
    if !report.archived.is_empty() {
        out.push_str(&format!(
            "\nCold vault archive ({} item(s)) stays FTS5-searchable:\n",
            report.archived.len()
        ));
        for rec in report.archived.iter().take(6) {
            out.push_str(&format!(
                "  ~ {} (~{} tok) -> restore via `lingonberry check --restore {}`\n",
                rec.name, rec.est_tokens, rec.name
            ));
        }
    }
    if !report.suggested_commands.is_empty() {
        out.push_str("\nSuggested next step:\n");
        for cmd in &report.suggested_commands {
            out.push_str(&format!("  $ {cmd}\n"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::read_cold_skill;

    fn test_disc() -> DiscoveryData {
        DiscoveryData {
            agents: vec![],
            keys: BTreeMap::new(),
            providers: BTreeMap::new(),
            library_dirs: vec![],
            ssh_hosts: vec![],
            git_projects: vec![],
            browsers: vec![],
            stores: vec![],
            keychain_slots: vec![],
        }
    }

    #[tokio::test]
    async fn check_detects_bloated_config_duplicate_stale_and_brief() {
        let tmp = tempfile::tempdir().unwrap();
        let ws = tmp.path().join("workspace");
        let vault = tmp.path().join("extra-vault");
        let home = tmp.path().join("lb-home");
        fs::create_dir_all(ws.join(".claude/skills/active-debugger")).unwrap();
        fs::create_dir_all(ws.join(".claude/skills/dormant-legacy")).unwrap();
        fs::create_dir_all(vault.join("active-debugger")).unwrap();

        // > 4KB always-loaded CLAUDE.md
        fs::write(ws.join("CLAUDE.md"), "rule line\n".repeat(600)).unwrap();

        fs::write(
            ws.join(".claude/skills/active-debugger/SKILL.md"),
            "---\nname: active-debugger\ndescription: Isolate failing tests and bisect root cause.\ntags: [debug, tests]\n---\nRun bisect.\n",
        )
        .unwrap();
        fs::write(
            vault.join("active-debugger/SKILL.md"),
            "---\nname: active-debugger\ndescription: Duplicate copy of debugger skill.\ntags: [debug]\n---\nDuplicate.\n",
        )
        .unwrap();
        fs::write(
            ws.join(".claude/skills/dormant-legacy/SKILL.md"),
            "---\nname: dormant-legacy\ndescription: Ancient deployment helper never used.\n---\nOld guide.\n",
        )
        .unwrap();

        let mut cfg = Config::default();

        cfg.user_asset_roots = Vec::new(); // never read the real home

        cfg.rerank_enabled = Some(false); // never call a live reranker
        cfg.skill_vault_paths = vec![vault.to_string_lossy().into_owned()];
        let store = SqliteStore::open_in_memory().unwrap();
        let disc = test_disc();

        // Log a recent read ONLY for active-debugger in workspace
        let _ = index_skill_catalog_with_archive(&cfg, &disc, Some(&ws), &store, &archive_skills_dir_in(&home));
        let active_entry = store
            .list_skills_catalog()
            .into_iter()
            .find(|e| e.name == "active-debugger" && e.source_kind == "workspace")
            .unwrap();
        store
            .log_skill_event("read", Some("debug test"), Some(&active_entry.id), Some(&active_entry.name))
            .unwrap();

        let report = run_check_audit_in(
            &cfg,
            &disc,
            Some(&ws),
            Some("isolate failing tests"),
            0, // stale_days=0 flags zero-read non-mini-harness skills
            &store,
            &home,
            false,
        )
        .await;

        assert!(report.summary.always_loaded_bytes > 4096);
        assert!(report.findings.iter().any(|f| f.kind == "bloated_config"));
        assert!(report.findings.iter().any(|f| f.kind == "duplicate_trigger" && f.name == "active-debugger"));
        assert!(report.findings.iter().any(|f| f.kind == "stale_unused" && f.name == "dormant-legacy"));
        let brief = report.brief.expect("task brief embedded");
        assert!(!brief.abstained);
        assert!(brief.hits.iter().any(|h| h.name == "active-debugger"));
    }

    #[tokio::test]
    async fn archive_and_restore_roundtrip_keeps_cold_fts_searchable() {
        let tmp = tempfile::tempdir().unwrap();
        let ws = tmp.path().join("workspace");
        let home = tmp.path().join("lb-home");
        let stale_dir = ws.join(".claude/skills/legacy-deploy-playbook");
        fs::create_dir_all(&stale_dir).unwrap();
        fs::write(
            stale_dir.join("SKILL.md"),
            "---\nname: legacy-deploy-playbook\ndescription: Blue green ECS canary rollback checklist.\ntags: [deploy, ecs]\n---\nRollback steps.\n",
        )
        .unwrap();

        let mut cfg = Config::default();

        cfg.user_asset_roots = Vec::new(); // never read the real home

        cfg.rerank_enabled = Some(false); // never call a live reranker
        let disc = test_disc();
        let store = SqliteStore::open_in_memory().unwrap();

        let arch = archive_skills_to_cold_vault_in(
            &["legacy-deploy-playbook".into()],
            &cfg,
            &disc,
            Some(&ws),
            &store,
            &home,
        )
        .unwrap();
        assert_eq!(arch.archived.len(), 1);
        assert!(!stale_dir.exists(), "original workspace directory moved to cold archive");
        assert!(Path::new(&arch.archived[0].archive_path).exists());

        // Still searchable via FTS5 + readable lazily
        let hits = store.search_skills_fts("canary rollback", 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].source_kind, "cold_archive");
        let doc = read_cold_skill(&store, "legacy-deploy-playbook", 4096).unwrap();
        assert!(doc.body.contains("Rollback steps"));

        // 100% reversible restore
        let res = restore_archived_skill_in("legacy-deploy-playbook", &cfg, &disc, Some(&ws), &store, &home)
            .unwrap();
        assert!(res.ok);
        assert!(stale_dir.join("SKILL.md").is_file(), "skill restored verbatim");
        assert_eq!(res.report.summary.cold_archive_count, 0);
    }

    #[test]
    fn rejects_path_traversal_and_unapproved_roots_on_archive() {
        let tmp = tempfile::tempdir().unwrap();
        let outside = tmp.path().join("secret-system-dir");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("SKILL.md"), "# do not move").unwrap();

        let mut cfg = Config::default();

        cfg.user_asset_roots = Vec::new(); // never read the real home

        cfg.rerank_enabled = Some(false); // never call a live reranker
        let disc = test_disc();
        let store = SqliteStore::open_in_memory().unwrap();
        let home = tmp.path().join("lb-home");

        let res = archive_skills_to_cold_vault_in(
            &[outside.to_string_lossy().into_owned(), "../etc/passwd".into()],
            &cfg,
            &disc,
            Some(&tmp.path().join("ws")),
            &store,
            &home,
        )
        .unwrap();
        assert!(res.archived.is_empty());
        assert_eq!(res.skipped.len(), 2);
        assert!(outside.join("SKILL.md").exists());
    }
}
