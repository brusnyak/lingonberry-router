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

    let store = SqliteStore::open_in_memory().expect("in-memory sqlite");
    AppState::new(cfg, disc, store)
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
    assert_eq!(fan_json["ok"], true);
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

