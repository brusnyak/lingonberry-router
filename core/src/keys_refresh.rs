//! Refresh persisted provider slots without exposing values or hashes.
use anyhow::{bail, Context, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path};

#[derive(Debug, Serialize)]
pub struct SlotVerdict {
    pub slot: String,
    pub verdict: &'static str,
}

fn refresh_store(home: &Path, slot: &str, value: &str, dry_run: bool) -> Result<SlotVerdict> {
    let (source, name) = slot.strip_prefix("store:").and_then(|s| s.split_once('|'))
        .context("invalid store slot")?;
    let path = home.join(source);
    let text = fs::read_to_string(&path).map_err(|_| anyhow::anyhow!("cannot read provider store"))?;
    let (old, updated) = replace_field(&text, source.ends_with(".json"), name, value)?;
    let changed = digest(&old) != digest(value);
    if changed && !dry_run {
        crate::secret_file::replace(&path, updated.as_bytes())
            .map_err(|_| anyhow::anyhow!("cannot replace provider store"))?;
    }
    Ok(verdict(slot, changed))
}

fn digest(value: &str) -> [u8; 32] { Sha256::digest(value.as_bytes()).into() }

fn verdict(slot: &str, changed: bool) -> SlotVerdict {
    SlotVerdict { slot: slot.to_string(), verdict: if changed { "changed" } else { "unchanged" } }
}

fn replace_field(text: &str, json: bool, name: &str, value: &str) -> Result<(String, String)> {
    if value.trim().is_empty() || value.contains(['\n', '\r', '\0']) {
        bail!("invalid provider value");
    }
    if json {
        let mut doc: serde_json::Value = serde_json::from_str(text)
            .map_err(|_| anyhow::anyhow!("invalid provider JSON"))?;
        let mut field = &mut doc;
        for part in name.split('.') {
            field = field.get_mut(part).context("provider field not found")?;
        }
        let old = field.as_str().context("provider field is not a string")?.to_string();
        *field = serde_json::Value::String(value.to_string());
        return Ok((old, format!("{}\n", serde_json::to_string_pretty(&doc)?)));
    }
    let mut old = None;
    let mut output = String::new();
    for line in text.split_inclusive('\n') {
        let raw = line.trim_end_matches(['\r', '\n']);
        let stripped = raw.trim_start();
        let entry = stripped.strip_prefix("export ").unwrap_or(stripped);
        if !entry.starts_with('#') {
            if let Some((key, val, delimiter)) = crate::stores::text_entry(entry) {
                if key.trim().trim_matches('"') == name {
                    if old.is_some() { bail!("ambiguous duplicate provider field"); }
                    old = Some(crate::stores::text_value(val, delimiter));
                    let prefix_len = raw.len() - entry.len();
                    output.push_str(&raw[..prefix_len]);
                    output.push_str(key);
                    output.push(delimiter);
                    if delimiter == ':' { output.push(' '); }
                    if delimiter == '=' {
                        output.push('"');
                        for c in value.chars() {
                            if matches!(c, '\\' | '"' | '$' | '`') { output.push('\\'); }
                            output.push(c);
                        }
                        output.push('"');
                    } else { output.push_str(&serde_json::to_string(value)?); }
                    if line.ends_with("\r\n") { output.push_str("\r\n"); }
                    else if line.ends_with('\n') { output.push('\n'); }
                    continue;
                }
            }
        }
        output.push_str(line);
    }
    Ok((old.context("provider field not found")?, output))
}

/// Configured global profiles only: never implicitly trust a project's fnox configuration.
fn sources(cfg: &crate::config::Config, home: &Path) -> BTreeMap<String, String> {
    use crate::discovery::{env_files, parse_fnox_list, provider_for_env, read_env_var_from_file};
    let scope = crate::types::EnvScope {
        cwd: None, project_hash: None, trusted: false,
        fnox_config_path: cfg.fnox_config_path.clone(),
        fnox_profiles: cfg.fnox_profiles.clone(), extra_env_files: Vec::new(),
        fnox_non_interactive: true,
    };
    let mut values = BTreeMap::new();
    if let Some(table) = crate::env_scope::run_fnox_scoped(&["--no-color", "list"], &scope) {
        for name in parse_fnox_list(&table) {
            if provider_for_env(&name).is_none() { continue; }
            if let Some(value) = crate::env_scope::run_fnox_scoped(&["get", &name], &scope) {
                if !value.trim().is_empty() { values.insert(name, value.trim().to_string()); }
            }
        }
    }
    // Same precedence as dispatch: process environment, then first env file, then fnox.
    for file in env_files(home).into_iter().rev() {
        if let Ok(text) = fs::read_to_string(&file) {
            for line in text.lines() {
                let name = line.split_once('=').map(|(k, _)| k.trim().trim_start_matches("export ").trim());
                if let Some(name) = name.filter(|n| provider_for_env(n).is_some()) {
                    if let Some(value) = read_env_var_from_file(&file, name) {
                        if !value.trim().is_empty() { values.insert(name.to_string(), value.trim().to_string()); }
                    }
                }
            }
        }
    }
    for (name, value) in std::env::vars() {
        if provider_for_env(&name).is_some() && !value.trim().is_empty() { values.insert(name, value.trim().to_string()); }
    }
    values
}

fn select_source<'a>(values: &'a BTreeMap<String, String>, provider: &str, names: &[&str]) -> Option<&'a str> {
    for name in names {
        if crate::discovery::provider_for_env(name).as_deref() != Some(provider) { continue; }
        if let Some(value) = values.get(*name).or_else(|| values.get(&name.to_ascii_uppercase())) {
            return Some(value.as_str());
        }
    }
    // An explicit account name that is missing must never receive another account's key.
    if names.iter().any(|name| crate::discovery::provider_for_env(name).is_some()) { return None; }
    let mut matches = values.iter().filter(|(name, _)| crate::discovery::provider_for_env(name).as_deref() == Some(provider));
    let first = matches.next()?;
    if matches.next().is_some() { None } else { Some(first.1.as_str()) }
}

/// Only slot names and changed/unchanged verdicts may escape this module.
pub fn refresh(cfg: &crate::config::Config, dry_run: bool) -> Result<Vec<SlotVerdict>> {
    let home = dirs::home_dir().context("home directory unavailable")?;
    let values = sources(cfg, &home);
    let mut results = Vec::new();
    for meta in crate::keychain::load_keychain_index() {
        let suffix = meta.slot.rsplit(':').next().unwrap_or_default();
        let Some(value) = select_source(&values, &meta.provider, &[&meta.label, suffix]) else {
            results.push(verdict(&meta.slot, false)); continue;
        };
        let changed = crate::keychain::resolve_keychain_secret(&meta.slot)
            .map(|old| digest(&old) != digest(value)).unwrap_or(true);
        if changed && !dry_run {
            crate::keychain::store_secret(&meta.slot, value, meta.clone())
                .map_err(|_| anyhow::anyhow!("cannot refresh Keychain slot"))?;
        }
        results.push(verdict(&meta.slot, changed));
    }
    for key in crate::stores::scan_stores(&home) {
        if key.source == ".env" || key.source == ".config/lingonberry/env" || key.source.starts_with(".pi/agent/") { continue; }
        let slot = format!("store:{}|{}", key.source, key.name);
        let leaf = key.name.rsplit('.').next().unwrap_or(&key.name);
        let Some(value) = select_source(&values, &key.provider, &[&key.name, leaf]) else {
            results.push(verdict(&slot, false)); continue;
        };
        results.push(refresh_store(&home, &slot, value, dry_run)?);
    }
    results.sort_by(|a, b| a.slot.cmp(&b.slot));
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_matching_never_crosses_provider_or_missing_account() {
        let values = BTreeMap::from([
            ("NIM_1".into(), "fake-nim".into()),
            ("OPENAI_API_KEY".into(), "fake-openai".into()),
        ]);
        assert_eq!(select_source(&values, "nim", &["OPENAI_API_KEY"]), None);
        assert_eq!(select_source(&values, "nim", &["NIM_2"]), None);
        assert_eq!(select_source(&values, "nim", &["nim_1"]), Some("fake-nim"));
        assert_eq!(select_source(&values, "nim", &["default"]), Some("fake-nim"));
        let mut ambiguous = values;
        ambiguous.insert("NIM_2".into(), "fake-second".into());
        assert_eq!(select_source(&ambiguous, "nim", &["default"]), None);
    }

    #[test]
    fn text_values_roundtrip_punctuation_and_yaml_equals() {
        let tmp = tempfile::tempdir().unwrap();
        let value = "fake$with\\slashes\"and'quotes`tick\t";
        fs::write(tmp.path().join("settings.env"), "NIM_1=old\n").unwrap();
        refresh_store(tmp.path(), "store:settings.env|NIM_1", value, false).unwrap();
        assert_eq!(crate::stores::resolve_store_value(tmp.path(), "settings.env", "NIM_1").as_deref(), Some(value));
        assert_eq!(crate::discovery::read_env_var_from_file(&tmp.path().join("settings.env"), "NIM_1").as_deref(), Some(value));
        assert_eq!(refresh_store(tmp.path(), "store:settings.env|NIM_1", value, true).unwrap().verdict, "unchanged");
        let (old, _) = replace_field("NIM_1: 'old=value'\n", false, "NIM_1", "new").unwrap();
        assert_eq!(old, "old=value");
    }

    #[test]
    fn dry_run_redacts_and_never_touches_store() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        let original = r#"{"env":{"NIM_1":"old-fake-private"},"other":42}"#;
        fs::write(&path, original).unwrap();
        let result = refresh_store(tmp.path(), "store:settings.json|env.NIM_1", "new-fake-private", true).unwrap();
        assert_eq!(serde_json::to_string(&result).unwrap(), r#"{"slot":"store:settings.json|env.NIM_1","verdict":"changed"}"#);
        assert_eq!(fs::read_to_string(path).unwrap(), original);
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
    }

    #[test]
    fn json_preserves_fields_and_unchanged_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        fs::write(&path, r#"{"env":{"NIM_1":"old-fake"},"other":42}"#).unwrap();
        refresh_store(tmp.path(), "store:settings.json|env.NIM_1", "new-fake", false).unwrap();
        let data = fs::read(&path).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&data).unwrap();
        assert_eq!(json["other"], 42);
        assert_eq!(json["env"]["NIM_1"], "new-fake");
        let before = fs::metadata(&path).unwrap().modified().unwrap();
        let count = fs::read_dir(tmp.path()).unwrap().count();
        assert_eq!(refresh_store(tmp.path(), "store:settings.json|env.NIM_1", "new-fake", false).unwrap().verdict, "unchanged");
        assert_eq!(fs::read(&path).unwrap(), data);
        assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), before);
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), count);
    }

    #[test]
    fn text_env_and_yaml_and_multiline_rejection() {
        let tmp = tempfile::tempdir().unwrap();
        for (file, original, expected) in [
            ("settings.env", "# keep\nexport NIM_1='old'\nOTHER=keep\n", "# keep\nexport NIM_1=\"new\"\nOTHER=keep\n"),
            ("settings.yml", "# keep\nNIM_1: 'old'\nother: keep\n", "# keep\nNIM_1: \"new\"\nother: keep\n"),
        ] {
            fs::write(tmp.path().join(file), original).unwrap();
            let slot = format!("store:{file}|NIM_1");
            refresh_store(tmp.path(), &slot, "new", false).unwrap();
            assert_eq!(fs::read_to_string(tmp.path().join(file)).unwrap(), expected);
            let error = refresh_store(tmp.path(), &slot, "private\ninjected", false).unwrap_err();
            assert!(!format!("{error:?}").contains("private"));
        }
    }
}
