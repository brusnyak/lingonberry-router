//! Model-based selection: word search + NIM embeddings shortlist, one call decides whether a
//! playbook is needed and one picks it. Off unless `smart_select` is set, because the task text
//! and asset descriptions leave the machine. Any failure returns the reason and the caller uses word search.

use crate::storage::SqliteStore;
use crate::types::SkillIndexEntry;
use sha2::{Digest, Sha256};
use std::time::Duration;

const EMBED: &str = "nvidia/nemotron-3.5-embed-1b";
const GATE: &str = PICK;
const PICK: &str = "nvidia/nemotron-3.5-super-vl-120b-a12b";
const SHORTLIST: usize = 30;
const DEADLINE: Duration = Duration::from_secs(4);
/// If the query embedding is not back by now, the pick runs on the word-search shortlist, which
/// leaves it time to answer inside `DEADLINE`. (embed-1b p90 0.4 s; embed-8b was p90 5 s.)
const EMBED_BUDGET: Duration = Duration::from_millis(1500);

const GATE_PROMPT: &str = "Answer NO only if the request is clearly one of: greeting or thanks; asking what a term means; \
looking up one fact, count or file; arithmetic or unit conversion; a single mechanical edit or command. \
Everything else, including vague or follow-up work requests, is YES. Reply with exactly YES or NO.";
const PICK_PROMPT: &str = "Pick up to 3 playbooks from the candidates that best help with the request, best first. \
Reply with ONLY a JSON array of exact names.";

pub struct Nim {
    pub base: String,
    pub keys: Vec<String>,
}

impl Nim {
    /// Two keys are enough for a query; start at a different slot each time to spread rate limits.
    pub fn from_env() -> Option<Nim> {
        const SLOTS: [&str; 7] = ["NIM_1", "NIM_2", "NIM_3", "NIM_4", "NIM_5", "NIM_6", "NVIDIA_API_KEY"];
        let start = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_micros() as usize)
            .unwrap_or(0);
        let keys: Vec<String> = (0..SLOTS.len())
            .filter_map(|i| crate::discovery::resolve_key_value(SLOTS[(start + i) % SLOTS.len()]))
            .take(2)
            .collect();
        let base = std::env::var("LINGONBERRY_NIM_BASE_URL")
            .ok()
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| "https://integrate.api.nvidia.com/v1".to_string());
        (!keys.is_empty()).then(|| Nim { base, keys })
    }

    /// Returns the JSON body, or the HTTP status on failure (0 for transport errors).
    async fn post(&self, path: &str, body: serde_json::Value, timeout: Duration) -> Result<serde_json::Value, u16> {
        let mut status = 0;
        for key in &self.keys {
            let sent = crate::agents::shared_http_client()
                .post(format!("{}/{path}", self.base))
                .timeout(timeout)
                .bearer_auth(key)
                .json(&body)
                .send()
                .await;
            match sent {
                Ok(r) if r.status().is_success() => return r.json().await.map_err(|_| 0),
                Ok(r) => status = r.status().as_u16(),
                Err(_) => status = 0,
            }
            if status != 429 {
                break;
            }
        }
        Err(status)
    }

    async fn embed(&self, texts: &[String], input_type: &str, timeout: Duration) -> Result<Vec<Vec<f32>>, u16> {
        let body = serde_json::json!({"model": EMBED, "input": texts, "input_type": input_type,
            "truncate": "END", "encoding_format": "float"});
        let json = self.post("embeddings", body, timeout).await?;
        let out: Vec<Vec<f32>> = json["data"]
            .as_array()
            .ok_or(0u16)?
            .iter()
            .map(|d| {
                let raw = d["embedding"].as_array().into_iter().flatten();
                normalize(raw.filter_map(|x| x.as_f64()).map(|x| x as f32).collect())
            })
            .collect();
        if out.len() == texts.len() { Ok(out) } else { Err(0) }
    }

    async fn chat(&self, model: &str, system: &str, user: &str, max_tokens: u32) -> Result<String, u16> {
        let body = serde_json::json!({"model": model, "temperature": 0, "max_tokens": max_tokens,
            "chat_template_kwargs": {"enable_thinking": false},
            "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}]});
        let json = self.post("chat/completions", body, DEADLINE).await?;
        Ok(json["choices"][0]["message"]["content"].as_str().ok_or(0u16)?.trim().to_string())
    }
}

fn normalize(mut v: Vec<f32>) -> Vec<f32> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 {
        v.iter_mut().for_each(|x| *x /= n);
    }
    v
}

fn doc_text(e: &SkillIndexEntry) -> String {
    format!("{}: {}", e.name, e.description)
}

fn doc_key(e: &SkillIndexEntry) -> String {
    format!("{:x}", Sha256::digest(format!("{EMBED}\n{}", doc_text(e))))
}

/// Embed catalog entries that have no vector yet. Returns (added, failed).
pub async fn index_vectors(nim: &Nim, store: &SqliteStore) -> (usize, usize) {
    let have = store.asset_vectors();
    let missing: Vec<(String, String)> = store
        .list_skills_catalog()
        .iter()
        .map(|e| (doc_key(e), doc_text(e)))
        .filter(|(k, _)| !have.contains_key(k))
        .collect();
    let (mut added, mut failed) = (0, 0);
    let mut queue: Vec<&[(String, String)]> = missing.chunks(32).collect();
    while let Some(batch) = queue.pop() {
        let texts: Vec<String> = batch.iter().map(|(_, t)| t.clone()).collect();
        match nim.embed(&texts, "passage", Duration::from_secs(60)).await {
            Ok(vectors) => {
                for ((key, _), v) in batch.iter().zip(vectors) {
                    added += store.put_asset_vector(key, &v).is_ok() as usize;
                }
            }
            // The provider's safety screen rejects a whole batch for one text: split to isolate it.
            Err(422) if batch.len() > 1 => {
                let (a, b) = batch.split_at(batch.len() / 2);
                queue.push(a);
                queue.push(b);
            }
            Err(_) => failed += batch.len(),
        }
    }
    (added, failed)
}

const GATE_DEADLINE: Duration = Duration::from_secs(2);

/// `Ok(vec![])` means no playbook is needed; `Err` says why to fall back to word search.
///
/// The gate runs first with its own short deadline: a slow NIM gate must not kill the pick.
/// A gate timeout or error counts as "needed" (silence is worse than one extra hint), so the
/// pick always runs on the word-search shortlist — which needs no embedding at all if the
/// query embedding is slow.
pub async fn select(nim: &Nim, task: &str, store: &SqliteStore) -> Result<Vec<(SkillIndexEntry, String)>, String> {
    let task: String = crate::discovery::redact_secrets(task).chars().take(2000).collect();
    let request = format!("Request: {task}");

    // Gate first: quick abstention decision. A slow or erroring gate never blocks the pick.
    let gate = tokio::time::timeout(GATE_DEADLINE, traced("gate", nim.chat(GATE, GATE_PROMPT, &request, 10)))
        .await;
    let abstain = gate
        .ok()
        .and_then(|g| g.ok())
        .map(|s| s.to_ascii_uppercase().starts_with("NO"))
        .unwrap_or(false);
    if abstain {
        return Ok(Vec::new());
    }

    // Pick on the word-search shortlist within the remaining overall budget.
    tokio::time::timeout(DEADLINE, pick(nim, &task, store))
        .await
        .unwrap_or_else(|_| Err(format!("model step over {}s", DEADLINE.as_secs())))
}

/// Per-call timing on stderr when `LINGONBERRY_SMART_TRACE` is set.
async fn traced<T>(step: &str, call: impl std::future::Future<Output = Result<T, u16>>) -> Result<T, u16> {
    let start = std::time::Instant::now();
    let out = call.await;
    if std::env::var_os("LINGONBERRY_SMART_TRACE").is_some() {
        let status = out.as_ref().err().copied().unwrap_or(200);
        eprintln!("smart {step} {}ms {status}", start.elapsed().as_millis());
    }
    out
}

fn failed(step: &str, status: u16) -> String {
    match status {
        0 => format!("{step} call failed (no reply)"),
        s => format!("{step} call failed (HTTP {s})"),
    }
}

/// The first `SHORTLIST` distinct names, in rank order.
fn unique_names<'a>(ranked: impl Iterator<Item = &'a SkillIndexEntry>) -> Vec<&'a SkillIndexEntry> {
    let mut seen = std::collections::HashSet::new();
    ranked.filter(|e| seen.insert(e.name.as_str())).take(SHORTLIST).collect()
}

async fn pick(nim: &Nim, task: &str, store: &SqliteStore) -> Result<Vec<(SkillIndexEntry, String)>, String> {
    let vectors = store.asset_vectors();
    if vectors.is_empty() {
        return Err("no embeddings yet (run `skills index`)".into());
    }
    let catalog = store.list_skills_catalog();
    let lexical = store.search_skills_fts(task, SHORTLIST);
    let query = traced("embed", nim.embed(&[task.to_string()], "query", EMBED_BUDGET))
        .await
        .ok()
        .and_then(|mut v| v.pop());
    let why = if query.is_some() { "model pick" } else { "model pick, word shortlist (embedding slow)" };
    let mut semantic: Vec<(f32, String)> = catalog
        .iter()
        .filter(|_| query.is_some())
        .filter_map(|e| {
            let v = vectors.get(&doc_key(e))?;
            Some((v.iter().zip(query.as_ref()?).map(|(a, b)| a * b).sum(), e.id.clone()))
        })
        .collect();
    semantic.sort_by(|a, b| b.0.total_cmp(&a.0));
    // Reciprocal rank fusion by NAME: the same skill is installed in several roots, and fusing by
    // id split its two ranks and let copies fill the shortlist.
    let by_id: std::collections::HashMap<&str, &SkillIndexEntry> =
        catalog.iter().map(|e| (e.id.as_str(), e)).collect();
    let mut fused: std::collections::BTreeMap<&str, (f64, &SkillIndexEntry)> = Default::default();
    let semantic = semantic.iter().filter_map(|(_, id)| by_id.get(id.as_str()).copied());
    for list in [unique_names(lexical.iter()), unique_names(semantic)] {
        for (rank, e) in list.into_iter().enumerate() {
            fused.entry(e.name.as_str()).or_insert((0.0, e)).0 += 1.0 / (60.0 + rank as f64);
        }
    }
    let mut order: Vec<(f64, &SkillIndexEntry)> = fused.into_values().collect();
    order.sort_by(|a, b| b.0.total_cmp(&a.0));
    let shortlist: Vec<SkillIndexEntry> = order
        .into_iter()
        .take(SHORTLIST)
        .map(|(score, e)| SkillIndexEntry { score, ..e.clone() })
        .collect();
    let list: Vec<String> = shortlist
        .iter()
        .map(|e| format!("- {}: {}", e.name, e.description.chars().take(200).collect::<String>()))
        .collect();
    let user = format!("Request: {task}\n\nCandidates:\n{}", list.join("\n"));
    let answer = traced("pick", nim.chat(PICK, PICK_PROMPT, &user, 300))
        .await
        .map_err(|s| failed("pick", s))?;
    let picked: Vec<String> = answer
        .find('[')
        .zip(answer.rfind(']'))
        .and_then(|(a, b)| answer.get(a..=b))
        .and_then(|json| serde_json::from_str(json).ok())
        .ok_or("pick reply was not a list")?;
    let hits: Vec<_> = picked
        .iter()
        .filter_map(|n| shortlist.iter().find(|e| &e.name == n))
        .take(3)
        .map(|e| (e.clone(), why.to_string()))
        .collect();
    if hits.is_empty() {
        return Err("pick named no candidate".into());
    }
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{routing::post, Json, Router};
    use serde_json::{json, Value};

    async fn fake(gate: &'static str, status: u16) -> Nim {
        fake_with(gate, status, 0).await
    }

    async fn fake_with(gate: &'static str, status: u16, query_delay_ms: u64) -> Nim {
        let app = Router::new()
            .route(
                "/embeddings",
                post(move |Json(b): Json<Value>| async move {
                    if b["input_type"] == "query" {
                        tokio::time::sleep(Duration::from_millis(query_delay_ms)).await;
                    }
                    let n = b["input"].as_array().map_or(0, |a| a.len());
                    let data: Vec<Value> = (0..n).map(|_| json!({"embedding": [1.0, 0.0]})).collect();
                    Json(json!({ "data": data }))
                }),
            )
            .route(
                "/chat/completions",
                post(move |Json(b): Json<Value>| async move {
                    let content = if b["messages"][0]["content"] == GATE_PROMPT { gate } else { "[\"invented\", \"beta\"]" };
                    let code = axum::http::StatusCode::from_u16(status).unwrap();
                    (code, Json(json!({"choices": [{"message": {"content": content}}]})))
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Nim { base, keys: vec!["test".into()] }
    }

    fn store() -> SqliteStore {
        let store = SqliteStore::open_in_memory().unwrap();
        let entries: Vec<SkillIndexEntry> = ["alpha", "beta"]
            .iter()
            .map(|n| serde_json::from_value(json!({"id": n, "name": n, "description": "d", "tags": [],
                "vault_path": "/v", "skill_path": format!("/v/{n}"), "est_tokens": 1, "sha256": n, "source_kind": "global"})).unwrap())
            .collect();
        store.replace_skills_catalog(&entries).unwrap();
        store
    }

    #[tokio::test]
    async fn picks_only_real_names_and_embeds_each_asset_once() {
        let (nim, store) = (fake("YES", 200).await, store());
        assert_eq!(index_vectors(&nim, &store).await, (2, 0));
        assert_eq!(index_vectors(&nim, &store).await, (0, 0));
        let hits = select(&nim, "fix the failing build", &store).await.unwrap();
        assert_eq!(hits.iter().map(|(e, _)| e.name.as_str()).collect::<Vec<_>>(), ["beta"]);
    }

    #[tokio::test]
    async fn gate_no_abstains_and_provider_errors_fall_back() {
        let store = store();
        let ok = fake("NO", 200).await;
        index_vectors(&ok, &store).await;
        assert!(select(&ok, "hi", &store).await.unwrap().is_empty());
        let err = select(&fake("YES", 500).await, "fix it", &store).await.unwrap_err();
        assert_eq!(err, "pick call failed (HTTP 500)");
    }

    #[tokio::test]
    async fn slow_query_embedding_still_gets_a_model_pick() {
        let store = store();
        let nim = fake_with("YES", 200, 3000).await;
        index_vectors(&nim, &store).await;
        // "beta" is in the word-search shortlist, so the pick works without the embedding.
        let hits = select(&nim, "beta", &store).await.unwrap();
        assert_eq!(hits[0].1, "model pick, word shortlist (embedding slow)");
    }

    #[test]
    fn normalize_zero_vector_stays_zero() {
        assert_eq!(normalize(vec![0.0, 0.0]), vec![0.0, 0.0]);
        assert_eq!(normalize(vec![0.0; 5]), vec![0.0; 5]);
    }

    #[test]
    fn normalize_unit_vector_is_unchanged() {
        assert_eq!(normalize(vec![1.0, 0.0]), vec![1.0, 0.0]);
        assert_eq!(normalize(vec![0.0, 1.0]), vec![0.0, 1.0]);
    }

    #[test]
    fn normalize_scales_to_unit_length() {
        let v = normalize(vec![3.0, 4.0]);
        assert!((v[0] - 0.6).abs() < 1e-6);
        assert!((v[1] - 0.8).abs() < 1e-6);
        let n: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((n - 1.0).abs() < 1e-6);
    }
}
