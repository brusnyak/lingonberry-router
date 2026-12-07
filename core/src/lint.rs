use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

fn find_skill_files(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut skills = Vec::new();
    for path in paths {
        find_skill_files_recursive(path, &mut skills);
    }
    skills.sort();
    skills.dedup();
    skills
}

fn find_skill_files_recursive(dir: &Path, skills: &mut Vec<PathBuf>) {
    if !dir.is_dir() {
        return;
    }

    let file_name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if file_name == ".git" || file_name == "node_modules" {
        return;
    }

    let skill_md = dir.join("SKILL.md");
    if skill_md.exists() {
        skills.push(skill_md);
    }

    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                find_skill_files_recursive(&path, skills);
            }
        }
    }
}

/// Parse frontmatter between the first two `---` lines.
/// Handles simple key: value and block scalars (>, |) for description.
fn parse_frontmatter(content: &str) -> Option<HashMap<String, String>> {
    let lines: Vec<&str> = content.lines().collect();
    if lines.len() < 2 || lines[0] != "---" {
        return None;
    }

    let mut end_idx = None;
    for (i, line) in lines.iter().enumerate().skip(1) {
        if *line == "---" {
            end_idx = Some(i);
            break;
        }
    }

    let end_idx = end_idx?;
    let mut frontmatter = HashMap::new();

    let mut i = 1;
    while i < end_idx {
        let line = lines[i];
        if let Some((key, value)) = line.split_once(':') {
            let key = key.trim();
            let value = value.trim();
            if !key.is_empty() {
                // Check for block scalar indicators
                if value == ">" || value == "|" || value.starts_with("> ") || value.starts_with("| ") {
                    // Block scalar: collect indented lines
                    let mut block_lines = Vec::new();
                    i += 1;
                    while i < end_idx {
                        let next_line = lines[i];
                        // Block scalar content must be indented relative to the key
                        if next_line.starts_with("  ") || next_line.starts_with("\t") || next_line.trim().is_empty() {
                            block_lines.push(next_line.trim_start());
                            i += 1;
                        } else {
                            break;
                        }
                    }
                    // For folded (>), join with spaces; for literal (|), join with newlines
                    let joined = if value.starts_with('>') {
                        block_lines.join(" ")
                    } else {
                        block_lines.join("\n")
                    };
                    // Block scalars may legally contain ': ', so remember which keys were blocks.
                    frontmatter.insert(format!("{key}{BLOCK_MARK}"), String::new());
                    frontmatter.insert(key.to_string(), joined.trim().to_string());
                } else {
                    frontmatter.insert(key.to_string(), value.to_string());
                    i += 1;
                }
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }

    Some(frontmatter)
}

const BLOCK_MARK: &str = "\u{1}block";

fn check_frontmatter_colon(frontmatter: &HashMap<String, String>) -> Vec<Value> {
    let mut issues = Vec::new();
    for (key, value) in frontmatter {
        let trimmed = value.trim();
        if trimmed.is_empty()
            || key.ends_with(BLOCK_MARK)
            || frontmatter.contains_key(&format!("{key}{BLOCK_MARK}"))
        {
            continue;
        }
        let first_char = trimmed.chars().next().unwrap_or(' ');
        if matches!(first_char, '"' | '\'' | '>' | '|' | '[' | '{') {
            continue;
        }
        if trimmed.contains(": ") || trimmed.contains(" #") {
            issues.push(serde_json::json!({
                "rule": "frontmatter_colon",
                "detail": format!("key '{}' has a plain value containing ': ' or ' #' which may be ambiguous", key)
            }));
        }
    }
    issues
}

fn check_name_mismatch(frontmatter: &HashMap<String, String>, skill_path: &Path) -> Vec<Value> {
    let mut issues = Vec::new();
    if let Some(name) = frontmatter.get("name") {
        let parent_dir = skill_path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("");
        if name != parent_dir {
            issues.push(serde_json::json!({
                "rule": "name_mismatch",
                "detail": format!("name '{}' does not match parent directory '{}'", name, parent_dir)
            }));
        }
    }
    issues
}

fn check_name_invalid(frontmatter: &HashMap<String, String>) -> Vec<Value> {
    let mut issues = Vec::new();
    if let Some(name) = frontmatter.get("name") {
        let valid = !name.is_empty()
            && name.len() <= 64
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            && !name.starts_with('-')
            && !name.ends_with('-')
            && !name.contains("--");
        if !valid {
            issues.push(serde_json::json!({
                "rule": "name_invalid",
                "detail": format!("name '{}' must match ^[a-z0-9]+(-[a-z0-9]+)*$ and be <= 64 chars", name)
            }));
        }
    }
    issues
}

fn check_description_missing(frontmatter: &HashMap<String, String>) -> Vec<Value> {
    let mut issues = Vec::new();
    let has_description = frontmatter
        .get("description")
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false);

    if !has_description {
        issues.push(serde_json::json!({
            "rule": "description_missing",
            "detail": "description is absent or empty (frontmatter key or block scalar)"
        }));
    }
    issues
}

fn check_description_too_long(frontmatter: &HashMap<String, String>) -> Vec<Value> {
    let mut issues = Vec::new();
    if let Some(desc) = frontmatter.get("description") {
        if desc.chars().count() > 1024 {
            issues.push(serde_json::json!({
                "rule": "description_too_long",
                "detail": format!("description is {} chars (max 1024)", desc.chars().count())
            }));
        }
    }
    issues
}

pub fn lint_skills(paths: &[std::path::PathBuf]) -> (usize, Vec<Value>) {
    let skill_files = find_skill_files(paths);
    let mut all_issues = Vec::new();

    for skill_file in &skill_files {
        let content = match fs::read_to_string(skill_file) {
            Ok(c) => c,
            Err(_) => {
                all_issues.push(serde_json::json!({
                    "path": skill_file.to_string_lossy().to_string(),
                    "rule": "read_error",
                    "detail": "failed to read SKILL.md"
                }));
                continue;
            }
        };

        let frontmatter = parse_frontmatter(&content).unwrap_or_default();
        let abs_path = skill_file.canonicalize().unwrap_or_else(|_| skill_file.clone());

        all_issues.extend(
            check_frontmatter_colon(&frontmatter)
                .into_iter()
                .map(|mut v| {
                    v["path"] = serde_json::json!(abs_path.to_string_lossy().to_string());
                    v
                })
                .collect::<Vec<_>>(),
        );

        all_issues.extend(
            check_name_mismatch(&frontmatter, skill_file)
                .into_iter()
                .map(|mut v| {
                    v["path"] = serde_json::json!(abs_path.to_string_lossy().to_string());
                    v
                })
                .collect::<Vec<_>>(),
        );

        all_issues.extend(
            check_name_invalid(&frontmatter)
                .into_iter()
                .map(|mut v| {
                    v["path"] = serde_json::json!(abs_path.to_string_lossy().to_string());
                    v
                })
                .collect::<Vec<_>>(),
        );

        all_issues.extend(
            check_description_missing(&frontmatter)
                .into_iter()
                .map(|mut v| {
                    v["path"] = serde_json::json!(abs_path.to_string_lossy().to_string());
                    v
                })
                .collect::<Vec<_>>(),
        );

        all_issues.extend(
            check_description_too_long(&frontmatter)
                .into_iter()
                .map(|mut v| {
                    v["path"] = serde_json::json!(abs_path.to_string_lossy().to_string());
                    v
                })
                .collect::<Vec<_>>(),
        );
    }

    (skill_files.len(), all_issues)
}

pub fn run_cli(paths: Vec<String>) -> i32 {
    let path_bufs: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    let (checked, issues) = lint_skills(&path_bufs);

    let output = serde_json::json!({
        "checked": checked,
        "issues": issues
    });

    println!("{}", serde_json::to_string_pretty(&output).unwrap());

    if issues.is_empty() {
        0
    } else {
        1
    }
}