use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use lingonberry_core::config::Config;
use lingonberry_core::mcp::handle_mcp_request;
use lingonberry_core::server::{build_router, AppState};
use lingonberry_core::storage::SqliteStore;
use lingonberry_core::types::{DiscoveryData, GraphExecutionStatus};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use tempfile::tempdir;
use tower::ServiceExt;

#[tokio::test]
async fn stdio_reports_unknown_admission_when_a_daemon_reply_is_lost() {
    use axum::http::HeaderMap;
    use axum::response::IntoResponse;
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use std::io::Write;
    use std::process::{Command, Stdio};

    const TOKEN: &str = "test-router-owner-token";
    let dir = tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = Config {
        port: listener.local_addr().unwrap().port(),
        ..Config::default()
    };
    fs::write(dir.path().join("config.json"), serde_json::to_vec(&config).unwrap()).unwrap();
    let token_path = dir.path().join("api.token");
    fs::write(&token_path, TOKEN).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&token_path, fs::Permissions::from_mode(0o400)).unwrap();
    }

    let daemon = tokio::spawn(async move {
        let app = Router::new()
            .route("/health", get(|| async { "ok" }))
            .route("/api/mcp", post(|headers: HeaderMap, Json(request): Json<Value>| async move {
                if headers.get("authorization").and_then(|value| value.to_str().ok())
                    != Some("Bearer test-router-owner-token") {
                    return StatusCode::UNAUTHORIZED.into_response();
                }
                match request["id"].as_u64() {
                    Some(1) => StatusCode::BAD_GATEWAY.into_response(),
                    Some(2) => Json(json!({ "jsonrpc": "2.0", "id": 99, "result": {} })).into_response(),
                    _ => Json(json!({ "jsonrpc": "2.0", "id": 3, "result": { "confirmed": true } })).into_response(),
                }
            }));
        axum::serve(listener, app).await.unwrap();
    });

    let state_dir = dir.path().to_path_buf();
    let output = tokio::task::spawn_blocking(move || {
        let mut bridge = Command::new(env!("CARGO_BIN_EXE_lingonberry-core"))
            .arg("mcp")
            .env("LINGONBERRY_HOME", state_dir)
            .env_remove("LINGONBERRY_MCP_LOCAL")
            .env_remove("LINGONBERRY_API_TOKEN")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = bridge.stdin.take().unwrap();
        for id in 1..=3 {
            writeln!(stdin, "{}", json!({
                "jsonrpc": "2.0", "id": id, "method": "tools/call",
                "params": {
                    "name": "lb_fanout",
                    "arguments": {
                        "prompts": ["First branch", "Second branch"],
                        "worker": "no-such-worker-for-mcp-test",
                        "read_only": true,
                        "wait_ms": 0
                    }
                }
            })).unwrap();
        }
        drop(stdin);
        bridge.wait_with_output().unwrap()
    }).await.unwrap();
    daemon.abort();
    assert!(output.status.success());
    let replies: Vec<Value> = String::from_utf8(output.stdout).unwrap().lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(replies.len(), 3);
    for (index, reply) in replies[..2].iter().enumerate() {
        assert_eq!(reply["id"], (index + 1) as u64);
        assert_eq!(reply["error"]["data"]["failure_class"], "mcp_daemon_response_unknown");
    }
    assert_eq!(replies[2]["result"]["confirmed"], true);
    assert!(!dir.path().join("router.db").exists(), "no local dispatch database may be opened");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(token_path).unwrap().permissions().mode() & 0o777, 0o400);
    }
}

/// Unrelated skills so IDF behaves like a real catalog (the brief abstains on 1-2 documents).
fn filler_vault() -> String {
    static DIR: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let dir = DIR.get_or_init(|| {
        let dir = tempdir().unwrap();
        for i in 0..12 {
            let skill = dir.path().join(format!("filler-{i}"));
            fs::create_dir_all(&skill).unwrap();
            fs::write(skill.join("SKILL.md"), format!("---\nname: filler-{i}\ndescription: Gardening notes volume {i}\n---\nSoil.\n")).unwrap();
        }
        dir
    });
    dir.path().to_string_lossy().into_owned()
}

fn isolate_state_dir() {
    static HOME: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    HOME.get_or_init(|| {
        let dir = tempdir().unwrap();
        std::env::set_var("LINGONBERRY_HOME", dir.path());
        dir
    });
}

fn build_test_state(mut skill_vault_paths: Vec<String>) -> AppState {
    isolate_state_dir();
    let mut cfg = Config::default();
    cfg.user_asset_roots = Vec::new(); // keep the real home directory out of tests
    skill_vault_paths.push(filler_vault());
    cfg.skill_vault_paths = skill_vault_paths;

    let mut keys = BTreeMap::new();
    keys.insert("nim".into(), vec!["NIM_1".into(), "NIM_2".into()]);

    let disc = DiscoveryData {
        agents: vec![lingonberry_core::types::Agent { id: "pi".into(), path: Some("/usr/bin/true".into()) }],
        keys,
        providers: BTreeMap::new(),
        library_dirs: vec![],
        ssh_hosts: vec![],
        git_projects: vec![],
        browsers: vec![],
        stores: vec![],
        keychain_slots: vec![],
    };

    let store = SqliteStore::open_in_memory().expect("in-memory sqlite");
    AppState::new(with_stub_proxy(cfg), disc, store)
}

async fn response_json(resp: axum::response::Response) -> Value {
    let bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

#[tokio::test]
async fn http_bearer_guard_and_doctor_trust_flow() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("fnox.toml"),
        "[profiles.staging]\nNIM_1 = { default = \"nvapi-local-test\" }\n",
    )
    .unwrap();
    let cwd_str = dir.path().to_string_lossy().to_string();

    let state = build_test_state(vec![]);
    let auth = format!("Bearer {}", state.api_token);
    let app = build_router(state.clone());

    // Mutating routes fail without bearer token
    for (method, uri, body) in [
        ("POST", "/api/workspaces/trust", json!({ "path": cwd_str }).to_string()),
        ("POST", "/api/skills/reindex", "{}".to_string()),
        ("POST", "/api/hygiene/run", "{}".to_string()),
    ] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header("content-type", "application/json")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "route {uri} should require bearer");
    }

    // Protected GET routes also fail without bearer token
    let unauth_doc = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/doctor?strict=1&cwd={}", cwd_str))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth_doc.status(), StatusCode::UNAUTHORIZED);

    // Strict doctor checks untrusted workspace and separates daemon_ok vs dispatch_ready
    let doc_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/doctor?strict=1&cwd={}", cwd_str))
                .header("authorization", &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(doc_resp.status(), StatusCode::OK);
    let doc = response_json(doc_resp).await;
    assert_eq!(doc["daemon_ok"], true);
    assert_eq!(doc["workspace_trust"]["trusted"], false);

    // Trust workspace with bearer token
    let trust_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/workspaces/trust")
                .header("authorization", &auth)
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "path": cwd_str, "profiles": ["staging"] }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(trust_resp.status(), StatusCode::OK);
    let trust_body = response_json(trust_resp).await;
    assert_eq!(trust_body["ok"], true);
    assert_eq!(trust_body["workspace"]["fnox_profiles"][0], "staging");

    // Doctor now reports trusted workspace
    let doc_after = response_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/doctor?cwd={}", cwd_str))
                    .header("authorization", &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(doc_after["workspace_trust"]["trusted"], true);

    // Revoke workspace trust cleanly
    let del_resp = app
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/api/workspaces/trust")
                .header("authorization", &auth)
                .header("content-type", "application/json")
                .body(Body::from(json!({ "path": cwd_str }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::OK);
    let del_body = response_json(del_resp).await;
    assert_eq!(del_body["ok"], true);
}

#[tokio::test]
async fn http_cold_skill_vault_search_redaction_and_prompts_render() {
    let vault = tempdir().unwrap();
    let skill_dir = vault.path().join("rust-gate-auditor");
    fs::create_dir_all(&skill_dir).unwrap();
    fs::write(
        skill_dir.join("SKILL.md"),
        "---\nname: rust-gate-auditor\ndescription: Verify Cargo tests and audit loopback routes.\n---\nRun cargo test --locked with NIM_1=nvapi-super-secret-value-1234567890.\n",
    )
    .unwrap();

    let state = build_test_state(vec![vault.path().to_string_lossy().to_string()]);
    let auth = format!("Bearer {}", state.api_token);
    let app = build_router(state.clone());

    let reindex = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/skills/reindex")
                .header("authorization", &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reindex.status(), StatusCode::OK);

    let search = response_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/api/skills/search?q=cargo%20tests")
                    .header("authorization", &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    let results = search["results"].as_array().unwrap();
    assert!(!results.is_empty());
    let first = results
        .iter()
        .find(|r| r["name"] == "rust-gate-auditor")
        .expect("indexed cold skill found via FTS5");
    let skill_id = first["id"].as_str().unwrap();

    // rerank_enabled=true fires the reranker by default (owner consent saved in config);
    // a NIM key is resolved from fnox, so rerank runs.
    state.config.lock().unwrap().rerank_enabled = Some(true);
    // Compact HTTP brief respects 1500B cap
    let brief_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/brief?task=verify%20cargo%20tests")
                .header("authorization", &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(brief_resp.status(), StatusCode::OK);
    let brief_bytes = to_bytes(brief_resp.into_body(), 64 * 1024).await.unwrap();
    assert!(brief_bytes.len() <= 1500, "brief exceeded 1500B: {}", brief_bytes.len());
    let brief_json: Value = serde_json::from_slice(&brief_bytes).unwrap();
    assert_eq!(brief_json["abstained"], false);
    assert_eq!(brief_json["reranked"], true);

    // Lazy read redacts leaked secrets
    let read_body = response_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/skills/read?id={skill_id}"))
                    .header("authorization", &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(read_body["ok"], true);
    let text = read_body["document"]["body"].as_str().unwrap();
    assert!(text.contains("Run cargo test --locked"));
    assert!(!text.contains("nvapi-super-secret-value-1234567890"));

    // Prompt rendering endpoint
    let render_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/prompts/render")
                .header("authorization", &auth)
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "id": "parallel-fanout-audit",
                        "variables": { "target": "core/src/server.rs" }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(render_resp.status(), StatusCode::OK);
    let rendered = response_json(render_resp).await;
    assert_eq!(rendered["ok"], true);
    assert!(rendered["rendered"]["rendered_prompt"]
        .as_str()
        .unwrap()
        .contains("core/src/server.rs"));

    // Hygiene run succeeds and leaves clean counts
    let hygiene_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/hygiene/run")
                .header("authorization", &auth)
                .header("content-type", "application/json")
                .body(Body::from(r#"{"vacuum":false,"dedup_memory":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(hygiene_resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn mcp_end_to_end_fanout_and_graph_human_checkpoint_resume() {
    let state = build_test_state(vec![]);

    // 1. Initialize + tools/list
    let list_resp = handle_mcp_request(
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
        &state,
    )
    .await;
    let tools = list_resp["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 5);

    // 2. Parallel fanout
    let fanout_resp = handle_mcp_request(
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "lingonberry_fanout",
                "arguments": {
                    "prompts": ["audit auth", "audit storage", "audit mcp"],
                    "wait_ms": 3000
                }
            }
        }),
        &state,
    )
    .await;
    let fan_json: Value =
        serde_json::from_str(fanout_resp["result"]["content"][0]["text"].as_str().unwrap())
            .unwrap();
    assert_eq!(fan_json["ok"], false);
    assert_eq!(fan_json["runs"].as_array().unwrap().len(), 3);

    // 3. Create GraphBuilder DAG with a human_checkpoint -> gate
    let create_resp = handle_mcp_request(
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "lingonberry_graph_create",
                "arguments": {
                    "name": "E2E Checkpoint Graph",
                    "description": "Pause for approval then pass gate",
                    "nodes": [
                        { "id": "cp", "label": "Owner Approval", "kind": "human_checkpoint", "prompt": "Approve deploy?" },
                        { "id": "gate", "label": "No-op Gate", "kind": "gate", "gate_cmd": "none" }
                    ],
                    "edges": [
                        { "from": "cp", "to": "gate", "condition": "always", "max_iterations": 1 }
                    ]
                }
            }
        }),
        &state,
    )
    .await;
    let created: Value =
        serde_json::from_str(create_resp["result"]["content"][0]["text"].as_str().unwrap())
            .unwrap();
    assert_eq!(created["ok"], true);
    let graph_id = created["graph"]["id"].as_str().unwrap().to_string();

    // 4. Start execution -> pauses at WaitingHuman checkpoint
    let run_resp = handle_mcp_request(
        &json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "lingonberry_graph_run",
                "arguments": { "graph_id": graph_id, "wait_ms": 3000 }
            }
        }),
        &state,
    )
    .await;
    let exec_paused: Value =
        serde_json::from_str(run_resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(exec_paused["ok"], true);
    assert_eq!(exec_paused["execution"]["status"], "waiting_human");
    let exec_id = exec_paused["execution"]["execution_id"]
        .as_str()
        .unwrap()
        .to_string();

    // 5. Approve checkpoint -> completes downstream gate node
    let resume_resp = handle_mcp_request(
        &json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "lingonberry_graph_run",
                "arguments": {
                    "graph_id": graph_id,
                    "execution_id": exec_id,
                    "action": "approve",
                    "note": "Approved in E2E test",
                    "wait_ms": 3000
                }
            }
        }),
        &state,
    )
    .await;
    let exec_done: Value =
        serde_json::from_str(resume_resp["result"]["content"][0]["text"].as_str().unwrap())
            .unwrap();
    assert_eq!(exec_done["ok"], true);
    assert_eq!(exec_done["execution"]["status"], "completed");

    // 6. Inspect via graph_status
    let status_resp = handle_mcp_request(
        &json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": {
                "name": "lingonberry_graph_status",
                "arguments": { "graph_id": graph_id }
            }
        }),
        &state,
    )
    .await;
    let status_json: Value =
        serde_json::from_str(status_resp["result"]["content"][0]["text"].as_str().unwrap())
            .unwrap();
    assert_eq!(status_json["ok"], true);
    let stored = state.store.get_graph_execution(&exec_id).unwrap();
    assert_eq!(stored.status, GraphExecutionStatus::Completed);

    // 7. Export graph Mermaid & CPM via MCP
    let export_resp = handle_mcp_request(
        &json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {
                "name": "lingonberry_graph_export",
                "arguments": { "graph_id": graph_id, "format": "dot" }
            }
        }),
        &state,
    )
    .await;
    let export_json: Value =
        serde_json::from_str(export_resp["result"]["content"][0]["text"].as_str().unwrap())
            .unwrap();
    assert_eq!(export_json["ok"], true);
    assert!(export_json["content"].as_str().unwrap().contains("digraph"));
    assert!(export_json["critical_path"]["makespan_weight"].as_u64().unwrap_or(0) >= 1);

    // 8. Run empirical eval-chop benchmark & Hermes status via MCP
    let eval_resp = handle_mcp_request(
        &json!({
            "jsonrpc": "2.0",
            "id": 8,
            "method": "tools/call",
            "params": {
                "name": "lingonberry_eval_chop",
                "arguments": { "live_api": false }
            }
        }),
        &state,
    )
    .await;
    let eval_json: Value =
        serde_json::from_str(eval_resp["result"]["content"][0]["text"].as_str().unwrap())
            .unwrap();
    assert_eq!(eval_json["prompt_count"], 20);
    assert_eq!(eval_json["structural"]["overlap_count"], 0);

    let hermes_resp = handle_mcp_request(
        &json!({
            "jsonrpc": "2.0",
            "id": 9,
            "method": "tools/call",
            "params": {
                "name": "lingonberry_hermes_status",
                "arguments": {}
            }
        }),
        &state,
    )
    .await;
    let hermes_json: Value =
        serde_json::from_str(hermes_resp["result"]["content"][0]["text"].as_str().unwrap())
            .unwrap();
    assert_eq!(hermes_json["ok"], true);
}

#[tokio::test]
async fn http_check_and_mcp_check_audit_enforces_auth_and_scans_bloat() {
    let dir = tempdir().unwrap();
    let ws = dir.path().join("project");
    fs::create_dir_all(ws.join(".claude/skills/stale-helper")).unwrap();
    fs::write(ws.join("AGENTS.md"), "rule\n".repeat(1200)).unwrap();
    fs::write(
        ws.join(".claude/skills/stale-helper/SKILL.md"),
        "---\nname: stale-helper\ndescription: Unused helper skill for E2E bloat scan.\n---\nLegacy workflow.\n",
    )
    .unwrap();

    let state = build_test_state(vec![]);
    let auth = format!("Bearer {}", state.api_token);
    let proxy_auth = format!("Bearer {}", state.proxy_token);
    let app = build_router(state.clone());

    // Unauthenticated & proxy_token rejected on /api/check and /api/check/archive
    let unauth = app
        .clone()
        .oneshot(Request::builder().uri("/api/check").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    let proxy_blocked = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/check/archive")
                .header("authorization", &proxy_auth)
                .header("content-type", "application/json")
                .body(Body::from(r#"{"targets":["stale-helper"]}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(proxy_blocked.status(), StatusCode::UNAUTHORIZED);

    // Authenticated GET /api/check scans workspace bloat & skill telemetry
    let cwd_q = ws.to_string_lossy().to_string();
    let check_resp = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/check?cwd={}&stale_days=0&task=unused%20helper", cwd_q))
                .header("authorization", &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(check_resp.status(), StatusCode::OK);
    let check_json = response_json(check_resp).await;
    assert!(check_json["summary"]["always_loaded_bytes"].as_u64().unwrap() > 4096);
    assert!(check_json["findings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["kind"] == "bloated_config" && f["name"] == "AGENTS.md"));
    assert!(check_json["brief"]["hits"]
        .as_array()
        .unwrap()
        .iter()
        .any(|h| h["name"] == "stale-helper"));

    // MCP lb_status action=check returns structured CheckReport within 5-tool schema
    let mcp_resp = handle_mcp_request(
        &json!({
            "jsonrpc": "2.0",
            "id": 21,
            "method": "tools/call",
            "params": {
                "name": "lb_status",
                "arguments": {
                    "action": "check",
                    "cwd": cwd_q,
                    "stale_days": 0
                }
            }
        }),
        &state,
    )
    .await;
    let mcp_json: Value =
        serde_json::from_str(mcp_resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert!(mcp_json["summary"]["active_skills_count"].as_u64().unwrap() >= 1);
}

#[tokio::test]
async fn mcp_fanout_honors_explicit_worker_model_and_rejects_incompatible_model() {
    let mut keys = BTreeMap::new();
    keys.insert("nim".into(), vec!["NIM_1".into(), "NIM_2".into()]);
    keys.insert("groq".into(), vec!["GROQ_API_KEY".into()]);
    let disc = DiscoveryData {
        agents: vec![lingonberry_core::types::Agent { id: "pi".into(), path: Some("/usr/bin/true".into()) }],
        keys,
        providers: BTreeMap::new(),
        library_dirs: vec![],
        ssh_hosts: vec![],
        git_projects: vec![],
        browsers: vec![],
        stores: vec![],
        keychain_slots: vec![],
    };
    let state = AppState::new(with_stub_proxy(Config::default()), disc, SqliteStore::open_in_memory().unwrap());

    // 1. Explicit worker=pi:nim + model + read_only=true is honored across all branches and reports unverified without gate
    let ok_resp = handle_mcp_request(
        &json!({
            "jsonrpc": "2.0",
            "id": 31,
            "method": "tools/call",
            "params": {
                "name": "lb_fanout",
                "arguments": {
                    "prompts": ["inspect auth module", "inspect db module"],
                    "worker": "pi:nim",
                    "model": "nvidia/nemotron-3-ultra-550b-a55b",
                    "read_only": true,
                    "wait_ms": 3000
                }
            }
        }),
        &state,
    )
    .await;
    let ok_json: Value =
        serde_json::from_str(ok_resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(ok_json["ok"], false);
    let runs = ok_json["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 2);
    for r in runs {
        assert_eq!(r["worker"], "pi:nim");
        assert_eq!(r["model"], "nvidia/nemotron-3-ultra-550b-a55b");
        assert_eq!(r["state"], "unverified", "error: {}", r["error"]);
    }

    // 2. Incompatible explicit worker + model is rejected loudly (ok=false, failure_class=model_unsupported)
    let bad_resp = handle_mcp_request(
        &json!({
            "jsonrpc": "2.0",
            "id": 32,
            "method": "tools/call",
            "params": {
                "name": "lb_fanout",
                "arguments": {
                    "prompts": ["check groq"],
                    "worker": "pi:groq",
                    "model": "nvidia/nemotron-3-ultra-550b-a55b",
                    "wait_ms": 3000
                }
            }
        }),
        &state,
    )
    .await;
    let bad_json: Value =
        serde_json::from_str(bad_resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(bad_json["ok"], false);
    assert_eq!(bad_json["failed_count"], 1);
    assert_eq!(bad_json["runs"][0]["state"], "failed");
    assert_eq!(bad_json["runs"][0]["failure_class"], "model_unsupported");
}

#[tokio::test]
async fn http_proxy_unknown_model_and_run_observability_and_doctor_worker_health() {
    let mut keys = BTreeMap::new();
    keys.insert("google".into(), vec!["UNSET_E2E_GOOGLE_KEY_XYZ".into()]);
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
    let state = AppState::new(Config::default(), disc, SqliteStore::open_in_memory().unwrap());
    let auth = format!("Bearer {}", state.api_token);
    let proxy_auth = format!("Bearer {}", state.proxy_token);
    let app = build_router(state.clone());

    // Proxy rejects unmapped/unknown models with 400 instead of silently routing to nim
    let proxy_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .header("authorization", &proxy_auth)
                .header("content-type", "application/json")
                .body(Body::from(r#"{"model":"nonexistent/foo","messages":[]}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(proxy_resp.status(), StatusCode::BAD_REQUEST);

    // /api/runs/:id/log returns 404 for unknown run
    let missing_log = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/runs/does-not-exist/log")
                .header("authorization", &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_log.status(), StatusCode::NOT_FOUND);

    // Insert a recorded run and verify /api/runs/:id/log, /apply (auth+400), /discard (auth+200)
    let seed_run: lingonberry_core::types::Run = serde_json::from_value(json!({
        "id": "e2e-obs-1",
        "worker": "pi:google",
        "prompt": "check auth",
        "state": "unverified",
        "failure_class": "ungated",
        "output": "audit complete",
        "created_at": chrono::Utc::now().to_rfc3339(),
        "steps": []
    }))
    .unwrap();
    state.store.insert_run(&seed_run).unwrap();

    let log_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/runs/e2e-obs-1/log")
                .header("authorization", &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(log_resp.status(), StatusCode::OK);
    let log_json = response_json(log_resp).await;
    assert_eq!(log_json["ok"], true);
    assert_eq!(log_json["state"], "unverified");
    assert_eq!(log_json["failure_class"], "ungated");
    assert_eq!(log_json["log"], "audit complete");

    let unauth_apply = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/runs/e2e-obs-1/apply")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth_apply.status(), StatusCode::UNAUTHORIZED);

    let missing_wt_apply = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/runs/e2e-obs-1/apply")
                .header("authorization", &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_wt_apply.status(), StatusCode::BAD_REQUEST);

    let unauth_discard = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/runs/e2e-obs-1/discard")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth_discard.status(), StatusCode::UNAUTHORIZED);

    let discard_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/runs/e2e-obs-1/discard")
                .header("authorization", &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(discard_resp.status(), StatusCode::OK);
    let discard_json = response_json(discard_resp).await;
    assert_eq!(discard_json["worktree_status"], "discarded");

    // /api/doctor includes 24h worker_health and reports ok=false when configured worker cannot answer
    let doc_resp = app
        .oneshot(
            Request::builder()
                .uri("/api/doctor")
                .header("authorization", &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(doc_resp.status(), StatusCode::OK);
    let doc_json = response_json(doc_resp).await;
    assert_eq!(doc_json["ok"], false);
    assert_eq!(doc_json["all_workers_can_answer"], false);
    let wh = doc_json["worker_health"].as_array().unwrap();
    assert_eq!(wh.len(), 1);
    assert_eq!(wh[0]["can_answer"], false);
    assert_eq!(wh[0]["total_24h"], 1);
    assert_eq!(wh[0]["ok_24h"], 1);
    assert_eq!(wh[0]["success_rate_24h"], 1.0);
}



/// Stands in for the local proxy so tests do not depend on a running daemon.
fn with_stub_proxy(mut cfg: Config) -> Config {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    cfg.port = listener.local_addr().unwrap().port();
    std::mem::forget(listener);
    cfg
}
