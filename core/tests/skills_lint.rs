//! Contract for `lingonberry-core skills lint`: Agent Skills spec checks plus the
//! unquoted-colon YAML failure that crashed `pi` workers (14 runs, 6 Dec 2026).
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::tempdir;

fn skill(root: &Path, dir: &str, body: &str) {
    let d = root.join(dir);
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("SKILL.md"), body).unwrap();
}

fn lint(root: &Path) -> (bool, serde_json::Value) {
    let home = tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lingonberry-core"))
        .env_clear()
        .env("HOME", home.path())
        .env("LINGONBERRY_HOME", home.path())
        .args(["skills", "lint", root.to_str().unwrap()])
        .output()
        .unwrap();
    let json = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("stdout not JSON ({e}): {}", String::from_utf8_lossy(&out.stdout)));
    (out.status.success(), json)
}

fn rules(json: &serde_json::Value, dir: &str) -> Vec<String> {
    json["issues"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["path"].as_str().unwrap().contains(&format!("/{dir}/")))
        .map(|i| i["rule"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn clean_tree_passes() {
    let t = tempdir().unwrap();
    skill(t.path(), "good-skill", "---\nname: good-skill\ndescription: Use when testing a clean skill.\n---\nBody\n");
    skill(t.path(), "quoted", "---\nname: quoted\ndescription: \"Use when: quoted colons are fine\"\n---\nBody\n");
    skill(t.path(), "block", "---\nname: block\ndescription: >\n  Use when: block scalars hold colons\n---\nBody\n");
    let (ok, json) = lint(t.path());
    assert!(ok, "{json}");
    assert_eq!(json["checked"], 3);
    assert_eq!(json["issues"].as_array().unwrap().len(), 0);
}

#[test]
fn flags_each_spec_violation_and_fails() {
    let t = tempdir().unwrap();
    skill(t.path(), "colon-bad", "---\nname: colon-bad\ndescription: Use when asked: do the thing\n---\nBody\n");
    skill(t.path(), "wrong-dir", "---\nname: other-name\ndescription: Use when names mismatch.\n---\nBody\n");
    skill(t.path(), "no-desc", "---\nname: no-desc\n---\nBody\n");
    skill(t.path(), "Bad_Name", "---\nname: Bad_Name\ndescription: Uppercase and underscore are invalid.\n---\nBody\n");
    let long = "x".repeat(1100);
    skill(t.path(), "too-long", &format!("---\nname: too-long\ndescription: {long}\n---\nBody\n"));
    let (ok, json) = lint(t.path());
    assert!(!ok, "lint must exit non-zero when issues exist");
    assert_eq!(json["checked"], 5);
    assert!(rules(&json, "colon-bad").contains(&"frontmatter_colon".to_string()), "{json}");
    assert!(rules(&json, "wrong-dir").contains(&"name_mismatch".to_string()), "{json}");
    assert!(rules(&json, "no-desc").contains(&"description_missing".to_string()), "{json}");
    assert!(rules(&json, "Bad_Name").contains(&"name_invalid".to_string()), "{json}");
    assert!(rules(&json, "too-long").contains(&"description_too_long".to_string()), "{json}");
}
