use lingonberry_core::config::Config;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::sync::{Arc, atomic::{AtomicBool, AtomicUsize, Ordering}};
use std::thread;
use std::time::Duration;

// Run the actual CLI with a fake key and a loopback proxy. Rerank is on by default
// (owner consent saved in config), so outbound NIM egress happens unless rerank is
// disabled in config; explicit --rerank forces it on. The trap confirms every HTTP
// attempt and that lexical fallback still works when the reranker fails open.
#[test]
fn brief_uses_rerank_by_default_and_respects_config() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let vault = dir.path().join("skills");
    fs::create_dir_all(&state).unwrap();
    let source = "---\nname: sqlite-concurrency-a\ndescription: Repair sqlite concurrency transactions\n---\nUse local tests.\n";
    for (name, text) in [("sqlite-concurrency-a", source), ("sqlite-concurrency-b", source)] {
        let skill = vault.join(name);
        fs::create_dir_all(&skill).unwrap();
        fs::write(skill.join("SKILL.md"), text.replace("sqlite-concurrency-a", name)).unwrap();
    }
    for n in 0..20 {
        let skill = vault.join(format!("garden-{n}"));
        fs::create_dir_all(&skill).unwrap();
        fs::write(skill.join("SKILL.md"), format!("---\nname: garden-{n}\ndescription: Gardening soil flowers\n---\n")).unwrap();
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let proxy = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let count = requests.clone();
    let done = stop.clone();
    let trap = thread::spawn(move || {
        while !done.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    count.fetch_add(1, Ordering::SeqCst);
                    let _ = stream.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(5)),
                Err(e) => panic!("proxy trap: {e}"),
            }
        }
    });
    // Join the trap before asserting so even a regression leaves no owned thread.
    let mut observations = Vec::new();
    for legacy_enabled in [None, Some(false), Some(true)] {
        let mut cfg = Config::default();
        if let Some(enabled) = legacy_enabled {
            cfg.rerank_enabled = Some(enabled);
        }
        cfg.user_asset_roots.clear();
        cfg.skill_vault_paths = vec![vault.to_string_lossy().into_owned()];
        let mut config = serde_json::to_value(&cfg).unwrap();
        if legacy_enabled.is_none() {
            config.as_object_mut().unwrap().remove("rerank_enabled");
        }
        fs::write(state.join("config.json"), serde_json::to_vec(&config).unwrap()).unwrap();
        for explicit in [None, Some(false), Some(true)] {
          for surface in ["brief", "mcp"] {
            let before = requests.load(Ordering::SeqCst);
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_lingonberry-core"));
            cmd.env_clear().env("PATH", "/usr/bin:/bin")
                .env("HOME", dir.path()).env("LINGONBERRY_HOME", &state)
                .env("NVIDIA_API_KEY", "public-test-placeholder")
                .env("HTTP_PROXY", &proxy).env("HTTPS_PROXY", &proxy)
                .env("ALL_PROXY", &proxy).env("NO_PROXY", "")
                .current_dir(dir.path());
            let output = if surface == "brief" {
                cmd.args(["brief", "sqlite concurrency"]);
                if explicit == Some(true) { cmd.arg("--rerank"); }
                cmd.output().unwrap()
            } else {
                cmd.arg("mcp").env("LINGONBERRY_MCP_LOCAL", "1")
                    .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
                let mut child = cmd.spawn().unwrap();
                let mut args = serde_json::json!({"task":"sqlite concurrency"});
                if let Some(approved) = explicit { args["rerank"] = approved.into(); }
                let request = serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                    "params":{"name":"lb_brief","arguments":args}});
                writeln!(child.stdin.take().unwrap(), "{request}").unwrap();
                child.wait_with_output().unwrap()
            };
            let mut value: Value = serde_json::from_slice(&output.stdout).unwrap();
            if surface == "mcp" {
                value = serde_json::from_str(value["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
            }
            observations.push((legacy_enabled, explicit, surface, requests.load(Ordering::SeqCst) - before, output.status.success(), value));
          }
        }
    }
    stop.store(true, Ordering::SeqCst);
    trap.join().unwrap();
    for (legacy, explicit, surface, calls, success, value) in observations {
        assert!(success);
        // rerank_enabled defaults to true; HTTP happens unless config explicitly sets false.
        let expect_http = legacy != Some(false);
        assert_eq!(calls > 0, expect_http, "surface={surface}, legacy={legacy:?}, explicit={explicit:?}: expected_http={expect_http}");
        let hit = value["hits"].as_array().unwrap().iter().find(|h| h["name"] == "sqlite-concurrency-a").expect("intended source selected");
        let path = std::path::Path::new(hit["path"].as_str().unwrap());
        assert_eq!(path, vault.join("sqlite-concurrency-a/SKILL.md"));
        assert_eq!(format!("{:x}", Sha256::digest(fs::read(path).unwrap())), format!("{:x}", Sha256::digest(source.as_bytes())));
    }
    println!("PASS: 18 CLI/MCP cases; rerank on by default, off only when config sets rerank_enabled=false; intended source selected in all cases.");
}
