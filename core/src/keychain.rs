//! Encrypted key storage via macOS Keychain (`security` CLI) with a non-secret metadata index
//! in `~/.lingonberry/keychain-slots.json`. Raw secrets are never written into index JSON,
//! snapshots, logs, or external agent configs.

use crate::config::lingonberry_home;
use crate::types::KeychainSlotMeta;
use anyhow::{bail, Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(target_os = "macos")]
use std::{io::Write, process::Stdio};

const SERVICE_NAME: &str = "lingonberry-router";

pub fn keychain_index_path(home_dir: &Path) -> PathBuf {
    home_dir.join("keychain-slots.json")
}

pub fn load_keychain_index() -> Vec<KeychainSlotMeta> {
    let path = keychain_index_path(&lingonberry_home());
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_keychain_index(slots: &[KeychainSlotMeta]) -> Result<()> {
    let lb_home = lingonberry_home();
    fs::create_dir_all(&lb_home)?;
    let path = keychain_index_path(&lb_home);
    let json = serde_json::to_string_pretty(slots)?;
    crate::secret_file::replace(&path, format!("{json}\n").as_bytes())?;
    Ok(())
}

/// Normalizes a slot identifier for macOS Keychain storage (`kc:<provider>:<slug>`).
pub fn make_slot_name(provider: &str, label: &str) -> String {
    let prov = provider
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect::<String>();
    let slug = label
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect::<String>()
        .trim_matches('_')
        .to_string();
    let suffix = if slug.is_empty() {
        "default".to_string()
    } else {
        slug
    };
    format!("kc:{prov}:{suffix}")
}

/// One `security -i` command line, with each value quoted for its tokenizer.
#[cfg(any(target_os = "macos", test))]
fn add_password_command(slot: &str, secret: &str) -> Result<String> {
    if slot.contains(['\n', '\r']) || secret.contains(['\n', '\r']) {
        bail!("key and slot name must be a single line");
    }
    let q = |v: &str| format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""));
    Ok(format!(
        "add-generic-password -U -s {} -a {} -w {}\n",
        q(SERVICE_NAME),
        q(slot),
        q(secret)
    ))
}

/// Stores an API key in macOS Keychain (on macOS) or falls back to an owner-only `0600`
/// secrets file inside `$LINGONBERRY_HOME` on headless Linux/test environments.
pub fn store_secret(slot: &str, value: &str, meta: KeychainSlotMeta) -> Result<()> {
    let secret = value.trim();
    if secret.is_empty() || secret.contains(['\n', '\r', '\0']) || slot.contains(['\n', '\r', '\0', '=']) {
        bail!("secret and slot must be nonempty single-line values");
    }

    #[cfg(target_os = "macos")]
    {
        // The command goes through stdin: argv is visible to every local process via `ps`.
        let mut child = Command::new("security")
            .arg("-i")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("failed to invoke macOS security CLI")?;
        child
            .stdin
            .take()
            .context("security stdin unavailable")?
            .write_all(add_password_command(slot, secret)?.as_bytes())?;
        let out = child.wait_with_output()?;
        if !out.status.success() {
            bail!("Keychain store failed");
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        let lb_home = lingonberry_home();
        fs::create_dir_all(&lb_home)?;
        write_fallback_secret(&lb_home, slot, secret)?;
    }

    let mut index = load_keychain_index();
    index.retain(|m| m.slot != meta.slot);
    index.push(meta);
    index.sort_by(|a, b| a.slot.cmp(&b.slot));
    save_keychain_index(&index)?;
    Ok(())
}

#[cfg(any(not(target_os = "macos"), test))]
fn write_fallback_secret(home: &Path, slot: &str, secret: &str) -> Result<()> {
    let path = home.join("secrets.env");
    let existing = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).context("cannot read fallback secret file"),
    };
    if existing.lines().any(|line| line.split_once('=') == Some((slot, secret))) { return Ok(()); }
    let mut lines: Vec<_> = existing.lines().filter(|l| !l.starts_with(&format!("{slot}="))).map(str::to_string).collect();
    lines.push(format!("{slot}={secret}"));
    crate::secret_file::replace(&path, format!("{}\n", lines.join("\n")).as_bytes())
}

pub fn resolve_keychain_secret(slot: &str) -> Option<String> {
    if !slot.starts_with("kc:") {
        return None;
    }

    #[cfg(target_os = "macos")]
    {
        let out = Command::new("security")
            .args(["find-generic-password", "-s", SERVICE_NAME, "-a", slot, "-w"])
            .output()
            .ok()?;
        if out.status.success() {
            let val = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !val.is_empty() {
                return Some(val);
            }
        }
        return None;
    }

    #[cfg(not(target_os = "macos"))]
    {
        let fallback_path = lingonberry_home().join("secrets.env");
        let text = fs::read_to_string(fallback_path).ok()?;
        for line in text.lines() {
            if let Some((k, v)) = line.split_once('=') {
                if k.trim() == slot && !v.trim().is_empty() {
                    return Some(v.trim().to_string());
                }
            }
        }
        None
    }
}

pub fn delete_secret(slot: &str) -> Result<bool> {
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("security")
            .args(["delete-generic-password", "-s", SERVICE_NAME, "-a", slot])
            .output();
    }
    #[cfg(not(target_os = "macos"))]
    {
        let fallback_path = lingonberry_home().join("secrets.env");
        if let Ok(existing) = fs::read_to_string(&fallback_path) {
            let kept: Vec<&str> = existing
                .lines()
                .filter(|l| !l.starts_with(&format!("{slot}=")))
                .collect();
            let _ = fs::write(&fallback_path, format!("{}\n", kept.join("\n")));
        }
    }

    let mut index = load_keychain_index();
    let before = index.len();
    index.retain(|m| m.slot != slot);
    let removed = index.len() < before;
    save_keychain_index(&index)?;
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_fallback_backs_up_changes_and_skips_identical_slots() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secrets.env");
        fs::write(&path, "kc:nim:one=fake-old\nkc:nim:other=fake-keep\n").unwrap();
        write_fallback_secret(dir.path(), "kc:nim:one", "fake-new").unwrap();
        let output = fs::read_to_string(&path).unwrap();
        assert!(output.contains("kc:nim:one=fake-new\n"));
        assert!(output.contains("kc:nim:other=fake-keep\n"));
        let backup = fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().path()).find(|p| p != &path).unwrap();
        assert_eq!(fs::read_to_string(backup).unwrap(), "kc:nim:one=fake-old\nkc:nim:other=fake-keep\n");
        let before = fs::metadata(&path).unwrap().modified().unwrap();
        write_fallback_secret(dir.path(), "kc:nim:one", "fake-new").unwrap();
        assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), before);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn keychain_stdin_command_quotes_values() {
        let cmd = add_password_command("kc:nim:x", r#"a b"c\d"#).unwrap();
        assert!(cmd.ends_with("-w \"a b\\\"c\\\\d\"\n"), "{cmd}");
        assert!(add_password_command("kc:nim:x", "a\nb").is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "writes and deletes one fake item in the real login Keychain"]
    fn keychain_roundtrip_with_fake_value() {
        let _env = crate::HOME_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("lbr-kc-{}", std::process::id()));
        std::env::set_var("LINGONBERRY_HOME", &dir);
        let slot = "kc:selftest:roundtrip";
        let fake = r#"fake value "quoted" \ $HOME"#;
        let meta: KeychainSlotMeta = serde_json::from_value(serde_json::json!({
            "slot": slot, "provider": "selftest", "label": "roundtrip",
            "cost_tier": "free_tier", "rpm_limit": 1, "created_at": 0.0
        }))
        .unwrap();
        store_secret(slot, fake, meta).unwrap();
        let got = resolve_keychain_secret(slot);
        delete_secret(slot).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(got.as_deref(), Some(fake));
    }

    #[test]
    fn slot_names_normalize_cleanly() {
        assert_eq!(make_slot_name("NIM", "Free Key 1"), "kc:nim:free_key_1");
        assert_eq!(make_slot_name("groq", ""), "kc:groq:default");
    }
}
