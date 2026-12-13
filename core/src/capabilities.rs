use crate::config::Config;
use crate::types::{DiscoveredWorker, KeyCostTier, ModelCapability};
use serde_json::{json, Value};
use std::collections::BTreeSet;

/// Infers model capabilities from model identifier and provider metadata without
/// requiring hardcoded routing tables per provider.
pub fn probe_model_capabilities(model_id: Option<&str>, provider: &str, agent: &str) -> Vec<String> {
    let mut caps: BTreeSet<ModelCapability> = BTreeSet::new();
    let lower_model = model_id.unwrap_or("").to_ascii_lowercase();
    let lower_prov = provider.to_ascii_lowercase();

    if lower_model.contains("vl")
        || lower_model.contains("vision")
        || lower_model.contains("gemini")
        || lower_model.contains("4o")
    {
        caps.insert(ModelCapability::Vision);
    }

    if lower_model.contains("reasoning")
        || lower_model.contains("reasoner")
        || lower_model.contains("ultra")
        || lower_model.contains("r1")
        || lower_model.contains("o1")
        || lower_model.contains("o3")
        || lower_model.contains("sonnet")
        || lower_model.contains("opus")
        || lower_model.contains("nano-omni")
        || lower_model.contains("neon")
        || lower_model.ends_with("-pro")
        || lower_model.contains("2.5-pro")
        // Thinking-model families the pool actually serves (NIM, Groq, Google).
        || lower_model.contains("-super")
        || lower_model.contains("gpt-oss")
        || lower_model.contains("gemini-2.5")
        || lower_model.contains("gemini-3")
        || lower_model.contains("kimi-k")
        || lower_model.contains("glm-")
        // These CLIs always run their vendor's frontier reasoning model, even with no model id.
        || matches!(agent, "claude" | "codex")
    {
        caps.insert(ModelCapability::Reasoning);
    }

    if lower_model.contains("coder")
        || lower_model.contains("bolt")
        || lower_model.contains("code")
        || lower_model.contains("sonnet")
        || lower_model.contains("codex")
        || lower_model.contains("qwen3")
        || lower_model.contains("deepseek")
        || matches!(agent, "claude" | "codex" | "opencode" | "kilo" | "pi")
    {
        caps.insert(ModelCapability::Coding);
    }

    if lower_model.contains("lightning")
        || lower_model.contains("flash")
        || lower_model.contains("instant")
        || lower_model.contains("bolt")
        || lower_model.contains("mini")
        || lower_prov == "groq"
    {
        caps.insert(ModelCapability::Fast);
    }

    if lower_model.contains("ultra")
        || lower_model.contains("550b")
        || lower_model.contains("opus")
        || lower_model.contains("sonnet")
        || lower_model.contains("neon")
        || lower_model.contains("2.5-pro")
        || lower_model.contains("gemini-4")
        || lower_model.contains("reasoner")
        || lower_model.contains("r1")
        || lower_prov == "openrouter"
        || agent == "claude"
        || agent == "codex"
    {
        caps.insert(ModelCapability::Orchestrator);
    }

    if lower_prov == "ollama"
        || lower_prov == "nim"
        || lower_prov == "groq"
        || lower_prov == "kilo"
        || lower_prov == "opencode"
        || lower_prov == "deepseek"
        || (lower_prov == "google" && lower_model.contains("flash"))
        || lower_model.contains(":free")
    {
        caps.insert(ModelCapability::Cheap);
    }

    if caps.is_empty() {
        caps.insert(ModelCapability::Fast);
    }

    caps.into_iter().map(|c| c.as_str().to_string()).collect()
}

/// Derives required and preferred capabilities from task classification and prompt signals.
/// True when `word` occurs in `lower` as a whole word (ASCII alphanumerics are word chars), so
/// "provisioning" does not match "vision" and "dagger" does not match "dag". Matches plurals ("images").
fn has_word(lower: &str, word: &str) -> bool {
    let bytes = lower.as_bytes();
    let mut from = 0;
    while let Some(pos) = lower[from..].find(word) {
        let start = from + pos;
        let end = start + word.len();
        let before_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
        let rest = &lower[end..];
        let after_ok = rest.is_empty()
            || !bytes[end].is_ascii_alphanumeric()
            || ((rest.starts_with('s') || rest.starts_with("es"))
                && rest.trim_start_matches("es").trim_start_matches('s').chars().next().map_or(true, |c| !c.is_ascii_alphanumeric()));
        if before_ok && after_ok {
            return true;
        }
        from = start + 1;
    }
    false
}

/// Prompt signals that the task needs an image-capable model.
pub fn prompt_needs_vision(prompt: &str) -> bool {
    let lower = prompt.to_ascii_lowercase();
    ["screenshot", "diagram", "image", "mockup", "vision", "ui snapshot"]
        .iter()
        .any(|kw| has_word(&lower, kw))
}

/// Prompt signals that an orchestrator-class model is preferred (scoring only, never a gate).
pub fn prompt_prefers_orchestrator(prompt: &str) -> bool {
    let lower = prompt.to_ascii_lowercase();
    ["orchestrate", "architecture", "multi-repo", "swarm", "dag"]
        .iter()
        .any(|kw| has_word(&lower, kw))
}

pub fn derive_task_capabilities(task_class: &str, raw_prompt: &str) -> (Vec<String>, Vec<String>) {
    let mut required: BTreeSet<ModelCapability> = BTreeSet::new();
    let mut preferred: BTreeSet<ModelCapability> = BTreeSet::new();

    match task_class {
        "engineering_build" => {
            required.insert(ModelCapability::Coding);
            preferred.insert(ModelCapability::Fast);
            preferred.insert(ModelCapability::Cheap);
        }
        "debug_fix" => {
            required.insert(ModelCapability::Coding);
            required.insert(ModelCapability::Reasoning);
            preferred.insert(ModelCapability::Fast);
        }
        "security_audit" => {
            required.insert(ModelCapability::Reasoning);
            preferred.insert(ModelCapability::Coding);
        }
        "research_plan" => {
            required.insert(ModelCapability::Reasoning);
            preferred.insert(ModelCapability::Orchestrator);
        }
        _ => {
            // general_synthesis: speed and price are preferences that rank workers, never a gate;
            // a pooled worker without the `fast` tag must still be able to summarise or draft.
            preferred.insert(ModelCapability::Fast);
            preferred.insert(ModelCapability::Cheap);
        }
    }

    // Intent overrides from prompt signals
    if prompt_needs_vision(raw_prompt) {
        required.insert(ModelCapability::Vision);
    }
    if prompt_prefers_orchestrator(raw_prompt) {
        preferred.insert(ModelCapability::Orchestrator);
    }

    (
        required.into_iter().map(|c| c.as_str().to_string()).collect(),
        preferred.into_iter().map(|c| c.as_str().to_string()).collect(),
    )
}

/// Evaluates how well a worker satisfies required + preferred capabilities.
/// Returns `(capability_score 0.0..=1.0, missing_required_capabilities)`.
pub fn evaluate_worker_capabilities(
    worker: &DiscoveredWorker,
    required: &[String],
    preferred: &[String],
) -> (f64, Vec<String>) {
    let worker_caps: BTreeSet<String> = if worker.capabilities.is_empty() {
        probe_model_capabilities(worker.model.as_deref(), &worker.provider, &worker.agent)
            .into_iter()
            .collect()
    } else {
        worker.capabilities.iter().cloned().collect()
    };

    let missing: Vec<String> = required
        .iter()
        .filter(|cap| !worker_caps.contains(cap.as_str()))
        .cloned()
        .collect();

    let req_ratio = if required.is_empty() {
        1.0
    } else {
        (required.len().saturating_sub(missing.len())) as f64 / required.len() as f64
    };
    let pref_hits = preferred
        .iter()
        .filter(|cap| worker_caps.contains(cap.as_str()))
        .count();
    let pref_ratio = if preferred.is_empty() {
        1.0
    } else {
        pref_hits as f64 / preferred.len() as f64
    };

    let cost_bonus = match worker.cost_tier {
        KeyCostTier::Local => 0.10,
        KeyCostTier::FreeTier => 0.06,
        KeyCostTier::MeteredPaid => 0.0,
    };

    let score = (0.70 * req_ratio + 0.20 * pref_ratio + cost_bonus).clamp(0.0, 1.0);
    (score, missing)
}

pub fn capability_matrix_payload(workers: &[DiscoveredWorker], cfg: &Config) -> Value {
    let worker_profiles: Vec<Value> = workers
        .iter()
        .map(|w| {
            let caps = if w.capabilities.is_empty() {
                probe_model_capabilities(w.model.as_deref(), &w.provider, &w.agent)
            } else {
                w.capabilities.clone()
            };
            json!({
                "worker_id": w.id,
                "agent": w.agent,
                "provider": w.provider,
                "model": w.model,
                "cost_tier": w.cost_tier.as_str(),
                "capabilities": caps,
            })
        })
        .collect();

    json!({
        "taxonomy": ["reasoning", "vision", "coding", "fast", "cheap", "orchestrator"],
        "task_policy": {
            "engineering_build": { "required": ["coding"], "preferred": ["fast", "cheap"] },
            "debug_fix": { "required": ["coding", "reasoning"], "preferred": ["fast"] },
            "security_audit": { "required": ["reasoning"], "preferred": ["coding"] },
            "research_plan": { "required": ["reasoning"], "preferred": ["orchestrator"] },
            "general_synthesis": { "required": [], "preferred": ["fast", "cheap"] }
        },
        "provider_rpm": cfg.provider_rpm,
        "workers": worker_profiles,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn general_synthesis_prefers_but_does_not_require_fast() {
        let (req, pref) = derive_task_capabilities("general_synthesis", "summarize the findings");
        assert!(req.is_empty(), "{req:?}");
        assert!(pref.contains(&"fast".to_string()));
    }

    #[test]
    fn probes_vision_and_coding_capabilities() {
        let vl = probe_model_capabilities(Some("nvidia/nemotron-3.5-super-vl-120b-a12b"), "nim", "pi");
        assert!(vl.contains(&"vision".to_string()));
        assert!(vl.contains(&"cheap".to_string()));

        let bolt = probe_model_capabilities(Some("nvidia/nemotron-3.5-bolt-e4b"), "nim", "pi");
        assert!(bolt.contains(&"coding".to_string()));
        assert!(bolt.contains(&"fast".to_string()));
    }

    #[test]
    fn research_capable_workers_are_marked_reasoning() {
        // Regression: research_plan requires reasoning, and no worker had it, so routing was score noise.
        for (model, prov, agent) in [
            (None, "", "codex"),
            (None, "", "claude"),
            (Some("nvidia/nemotron-3.5-super-vl-120b-a12b"), "nim", "pi"),
            (Some("openai/gpt-oss-120b"), "groq", "pi"),
            (Some("gemini-2.5-flash"), "google", "pi"),
        ] {
            let caps = probe_model_capabilities(model, prov, agent);
            assert!(caps.contains(&"reasoning".to_string()), "{agent}/{model:?} lacks reasoning: {caps:?}");
        }
        let bolt = probe_model_capabilities(Some("nvidia/nemotron-3.5-bolt-e4b"), "nim", "pi");
        assert!(!bolt.contains(&"reasoning".to_string()), "small fast models stay non-reasoning");
    }

    #[test]
    fn evaluates_capability_fit_and_missing_list() {
        let worker = DiscoveredWorker {
            id: "pi:nim".into(),
            agent: "pi".into(),
            key_name: None,
            provider: "nim".into(),
            base_url: Some("https://integrate.api.nvidia.com/v1".into()),
            model: Some("nvidia/nemotron-3.5-bolt-e4b".into()),
            write_access: true,
            path: None,
            cost_tier: KeyCostTier::FreeTier,
            is_remote: false,
            ssh_host: None,
            tunnel_port: None,
            capabilities: vec!["coding".into(), "fast".into(), "cheap".into()],
        };
        let (score, missing) =
            evaluate_worker_capabilities(&worker, &["coding".into(), "vision".into()], &["fast".into()]);
        assert_eq!(missing, vec!["vision".to_string()]);
        assert!(score > 0.5 && score < 0.9);
    }

    #[test]
    fn probes_orchestrator_and_fast_executor_pairs() {
        let neon = probe_model_capabilities(Some("gemini-4-neon"), "google", "pi");
        assert!(neon.contains(&"orchestrator".to_string()));
        assert!(neon.contains(&"reasoning".to_string()));
        assert!(neon.contains(&"vision".to_string()));

        let ds = probe_model_capabilities(Some("deepseek-v4-flash"), "deepseek", "pi");
        assert!(ds.contains(&"fast".to_string()));
        assert!(ds.contains(&"cheap".to_string()));
        assert!(ds.contains(&"coding".to_string()));
    }

    /// Vision gate: a vision-required task must never select a worker lacking vision,
    /// regardless of preference score or cost tier.
    #[test]
    fn vision_prompt_excludes_non_vision_workers() {
        let vision_worker = DiscoveredWorker {
            id: "pi:nim-vl".into(),
            agent: "pi".into(),
            key_name: None,
            provider: "nim".into(),
            base_url: Some("https://integrate.api.nvidia.com/v1".into()),
            model: Some("nvidia/nemotron-3.5-super-vl-120b-a12b".into()),
            write_access: true,
            path: None,
            cost_tier: KeyCostTier::FreeTier,
            is_remote: false,
            ssh_host: None,
            tunnel_port: None,
            capabilities: vec!["vision".into(), "coding".into(), "cheap".into()],
        };
        let fast_worker = DiscoveredWorker {
            id: "pi:groq-fast".into(),
            agent: "pi".into(),
            key_name: None,
            provider: "groq".into(),
            base_url: Some("https://api.groq.com/openai/v1".into()),
            model: Some("llama-3.3-70b-versatile".into()),
            write_access: true,
            path: None,
            cost_tier: KeyCostTier::FreeTier,
            is_remote: false,
            ssh_host: None,
            tunnel_port: None,
            capabilities: vec!["fast".into(), "coding".into(), "cheap".into()],
        };
        let (req, pref) = derive_task_capabilities(
            "general_synthesis",
            "draw a diagram of the architecture from this screenshot",
        );
        assert!(req.contains(&"vision".to_string()));
        let (_score, missing) = evaluate_worker_capabilities(&vision_worker, &req, &pref);
        assert!(
            !missing.contains(&"vision".to_string()),
            "vision worker must satisfy vision requirement: missing={missing:?}"
        );
        let (_score, missing) = evaluate_worker_capabilities(&fast_worker, &req, &pref);
        assert!(
            missing.contains(&"vision".to_string()),
            "non-vision worker must be missing vision: missing={missing:?}"
        );
    }

    #[test]
    fn keyword_capabilities_match_whole_words_only() {
        assert!(!prompt_needs_vision("implement dependency provisioning for gates"));
        assert!(!prompt_needs_vision("revision history and imagery-free text"));
        assert!(prompt_needs_vision("compare this screenshot with the mockup"));
        assert!(prompt_needs_vision("Describe the images in docs/"));
        assert!(prompt_needs_vision("vision: check the UI snapshot"));
        assert!(!prompt_prefers_orchestrator("use a dagger to cut the adage"));
        assert!(prompt_prefers_orchestrator("build a DAG of tasks"));
        assert!(prompt_prefers_orchestrator("review the architecture"));
    }
}
