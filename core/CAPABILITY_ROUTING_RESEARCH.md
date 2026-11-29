# Research: Capability-Based Routing Patterns for LLM Routers

**Project:** Lingonberry Router (`core/`, Rust, `lingonberry-core`)
**Objective:** Map task types to model capabilities (reasoning, vision, coding, fast, cheap, orchestrator) instead of hardcoded model IDs.
**Status:** Research findings with concrete patterns and examples.

---

## 1. Source of Truth

The following files were examined as authoritative sources:

| File | Role |
|------|------|
| `core/src/discovery.rs` | `known_provider()` — hardcoded provider → (base_url, style, default_model) map; `build_workers()` — constructs `DiscoveredWorker` with `model: Option<String>` |
| `core/src/types.rs` | `DiscoveredWorker`, `KeyCostTier` (Local/FreeTier/MeteredPaid), `ReceiptSelection` |
| `core/src/harness.rs` | `infer_cost_tier()` — provider → cost tier; `build_readiness_report()` |
| `core/src/agents.rs` | `route_prompt_with_budget()` — constraint filter + `preference_score()` selection; `cook_prompt()` — archetype task classification (debug_fix, security_audit, engineering_build, research_plan); `classify_complexity()` |
| `core/src/registry.rs` | `Registry` — key leasing, headroom (RPM/inflight), `select_best_worker()` |
| `core/src/config.rs` | `Config` — `key_tiers`, `provider_rpm`, `paid_keys_require_approval`, no capability model |
| `core/src/server.rs:1826` | `get_capabilities()` — `/api/capabilities` endpoint (currently only reports discovered providers, not model capabilities) |

## 2. Current State: Hardcoded Model IDs

Today Lingonberry routes by **provider + hardcoded model ID**:

- `discovery.rs:known_provider()` returns a fixed default model per provider (e.g., `nim` → `nvidia/nemotron-3.5-super-vl-120b-a12b`, `groq` → `llama-3.3-70b-versatile`, `google` → `gemini-2.5-flash`).
- `build_workers()` stamps `DiscoveredWorker.model` from that table.
- `route_prompt_with_budget()` picks a worker by headroom + `preference_score()` (worker order ranking + cost-tier bonus), **not** by task fit.
- `cook_prompt()` classifies the prompt into a task class (`debug_fix`, `security_audit`, `engineering_build`, `research_plan`, `general_synthesis`) via BM25 keyword matching, but that classification only drives `gate`/`effort`/`command` — it never influences which model capability is selected.

**Problem:** If a prompt needs vision, the router has no way to know `pi:nim` serves a vision-capable model vs. a text-only model, short of matching the hardcoded ID string. Adding a new model requires editing Rust source (`known_provider()`), not config.

## 3. Capability-Based Routing Patterns

Below are six concrete patterns, each with a Rust sketch that fits the existing codebase, plus a config example and a worked routing decision.

---

### Pattern 1: Capability-Tagged Worker Registry

**Idea:** Every worker declares a set of capabilities instead of (or in addition to) a bare model ID. Routing matches required capabilities against worker tags.

**Capability taxonomy:**

| Capability | Meaning | Example models (Lingonberry pool) |
|------------|---------|-----------------------------------|
| `reasoning` | Multi-step, math, algorithms, planning | `nvidia/nemotron-3-nano-omni-30b-a3b-reasoning`, `nemotron-3.5-lightning-30b-a3b` |
| `vision` | Image / diagram / document image input | `nvidia/nemotron-3.5-super-vl-120b-a12b` |
| `coding` | Code gen, refactor, debug | `nvidia/nemotron-3.5-bolt-e4b` |
| `fast` | Low-latency simple turns | `nemotron-3.5-lightning-30b-a3b`, `nemotron-3.5-bolt-e4b` |
| `cheap` | Free-tier or local, cost-sensitive | NIM free tier, `ollama` local |
| `orchestrator` | Multi-step coordination, fanout, planning | `nvidia/nemotron-3-ultra-550b-a55b` |

**Rust sketch:**

```rust
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelCapability {
    Reasoning,
    Vision,
    Coding,
    Fast,
    Cheap,
    Orchestrator,
}

impl ModelCapability {
    pub fn as_str(&self) -> &'static str {
        match self {
            ModelCapability::Reasoning => "reasoning",
            ModelCapability::Vision => "vision",
            ModelCapability::Coding => "coding",
            ModelCapability::Fast => "fast",
            ModelCapability::Cheap => "cheap",
            ModelCapability::Orchestrator => "orchestrator",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "reasoning" => Some(ModelCapability::Reasoning),
            "vision" => Some(ModelCapability::Vision),
            "coding" => Some(ModelCapability::Coding),
            "fast" => Some(ModelCapability::Fast),
            "cheap" => Some(ModelCapability::Cheap),
            "orchestrator" => Some(ModelCapability::Orchestrator),
            _ => None,
        }
    }

    pub fn all() -> &'static [ModelCapability] {
        &[
            ModelCapability::Reasoning,
            ModelCapability::Vision,
            ModelCapability::Coding,
            ModelCapability::Fast,
            ModelCapability::Cheap,
            ModelCapability::Orchestrator,
        ]
    }
}

/// Worker declares capabilities; model ID becomes optional metadata, not the routing key.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapabilityProfile {
    pub model_id: Option<String>,        // hardcoded ID becomes advisory only
    pub capabilities: BTreeSet<ModelCapability>,
    pub cost_tier: KeyCostTier,
    pub latency_class: LatencyClass,     // low / medium / high
    pub max_output_tokens: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LatencyClass {
    Low,    // fast path
    Medium, // standard
    High,   // reasoning / heavy
}

/// Extended worker: existing DiscoveredWorker fields + capability profile.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapableWorker {
    pub id: String,
    pub provider: String,
    pub agent: String,
    pub key_name: Option<String>,
    pub base_url: Option<String>,
    pub model: Option<String>,
    pub cost_tier: KeyCostTier,
    pub capabilities: BTreeSet<ModelCapability>,
    pub latency: LatencyClass,
    pub write_access: bool,
    pub path: Option<String>,
}

impl CapableWorker {
    /// True if the worker satisfies every required capability.
    pub fn satisfies(&self, required: &HashSet<ModelCapability>) -> bool {
        required.iter().all(|c| self.capabilities.contains(c))
    }

    /// How many of the required capabilities are missing (0 = perfect match).
    pub fn missing_count(&self, required: &HashSet<ModelCapability>) -> usize {
        required.iter().filter(|c| !self.capabilities.contains(*c)).count()
    }
}
```

**Config example (`~/.lingonberry/capabilities.json`):**

```json
{
  "providers": {
    "nim": {
      "base_url": "https://integrate.api.nvidia.com/v1",
      "models": {
        "nvidia/nemotron-3-ultra-550b-a55b": {
          "capabilities": ["orchestrator", "reasoning"],
          "latency": "high",
          "cost_tier": "metered_paid",
          "max_output_tokens": 8192
        },
        "nvidia/nemotron-3-nano-omni-30b-a3b-reasoning": {
          "capabilities": ["reasoning", "coding"],
          "latency": "medium",
          "cost_tier": "free_tier",
          "max_output_tokens": 4096
        },
        "nvidia/nemotron-3.5-super-vl-120b-a12b": {
          "capabilities": ["vision", "reasoning"],
          "latency": "medium",
          "cost_tier": "free_tier",
          "max_output_tokens": 4096
        },
        "nvidia/nemotron-3.5-bolt-e4b": {
          "capabilities": ["coding", "fast"],
          "latency": "low",
          "cost_tier": "free_tier",
          "max_output_tokens": 4096
        },
        "nvidia/nemotron-3.5-lightning-30b-a3b": {
          "capabilities": ["fast", "reasoning"],
          "latency": "low",
          "cost_tier": "free_tier",
          "max_output_tokens": 4096
        }
      }
    },
    "ollama": {
      "base_url": "http://127.0.0.1:11434/v1",
      "models": {
        "qwen2.5-coder:7b": {
          "capabilities": ["coding", "cheap"],
          "latency": "low",
          "cost_tier": "local",
          "max_output_tokens": 4096
        }
      }
    }
  },
  "default_capabilities_per_provider": {
    "nim": ["reasoning"],
    "groq": ["fast"],
    "google": ["fast", "reasoning"],
    "openrouter": ["orchestrator"]
  }
}
```

---

### Pattern 2: Declarative Task → Capability Routing Table

**Idea:** A config table maps task classes (or keyword-matched intents) to required capabilities. The router looks up required capabilities for a task class, then filters workers by those capabilities. This replaces hardcoded model ID selection with declarative policy.

**Rust sketch:**

```rust
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TaskCapabilityMap {
    /// task_class -> required capabilities (all must be satisfied)
    pub required: BTreeMap<String, BTreeSet<ModelCapability>>,
    /// task_class -> preferred (nice-to-have) capabilities, used as tie-breakers
    pub preferred: BTreeMap<String, BTreeSet<ModelCapability>>,
    /// task_class -> max acceptable cost tier (Local < FreeTier < MeteredPaid)
    pub max_cost_tier: BTreeMap<String, KeyCostTier>,
    /// Whether this task class requires explicit approval for paid keys
    pub paid_requires_approval: BTreeMap<String, bool>,
}

impl Default for TaskCapabilityMap {
    fn default() -> Self {
        Self {
            required: [
                ("engineering_build".into(), ["coding"].into_iter().collect()),
                ("debug_fix".into(), ["coding", "reasoning"].into_iter().collect()),
                ("security_audit".into(), ["reasoning"].into_iter().collect()),
                ("research_plan".into(), ["reasoning", "orchestrator"].into_iter().collect()),
                ("general_synthesis".into(), ["fast"].into_iter().collect()),
            ]
            .into_iter()
            .collect(),
            preferred: [
                ("debug_fix".into(), ["fast"].into_iter().collect()),
                ("engineering_build".into(), ["fast"].into_iter().collect()),
            ]
            .into_iter()
            .collect(),
            max_cost_tier: [
                ("research_plan".into(), KeyCostTier::MeteredPaid),
                ("engineering_build".into(), KeyCostTier::FreeTier),
                ("debug_fix".into(), KeyCostTier::FreeTier),
                ("security_audit".into(), KeyCostTier::MeteredPaid),
            ]
            .into_iter()
            .collect(),
            paid_requires_approval: [
                ("research_plan".into(), true),
                ("security_audit".into(), true),
            ]
            .into_iter()
            .collect(),
        }
    }
}
```

**Routing algorithm:**

```rust
pub fn select_capable_worker(
    workers: &[CapableWorker],
    task_class: &str,
    required_caps: &HashSet<ModelCapability>,
    allow_paid: bool,
    registry: &Registry,
) -> Option<CapableWorker> {
    let now = now_sec();

    // 1. Hard filter: must satisfy ALL required capabilities.
    let mut candidates: Vec<&CapableWorker> = workers
        .iter()
        .filter(|w| w.satisfies(required_caps))
        .collect();

    // 2. Cost-tier ceiling: drop workers above the task's max cost tier unless approved.
    if let Some(ceiling) = task_map.max_cost_tier.get(task_class) {
        let before = candidates.len();
        candidates.retain(|w| w.cost_tier <= *ceiling || allow_paid);
        if candidates.len() < before {
            // record exclusion for receipt
        }
    }

    // 3. Paid-key approval gate.
    if !allow_paid {
        candidates.retain(|w| w.cost_tier != KeyCostTier::MeteredPaid);
    }

    // 4. Availability: headroom > 0, not cooling down, not down.
    candidates.retain(|w| {
        let has_headroom = registry.provider_headroom(&w.provider) > 0;
        let not_cooling = /* check k.cooling_until <= now */ true;
        has_headroom && not_cooling
    });

    if candidates.is_empty() {
        return None;
    }

    // 5. Tie-break: count preferred capabilities satisfied, then headroom, then cost.
    let preferred = task_map.preferred.get(task_class);
    candidates.sort_by(|a, b| {
        let a_pref = preferred.map(|p| p.intersection(&a.capabilities).count()).unwrap_or(0);
        let b_pref = preferred.map(|p| p.intersection(&b.capabilities).count()).unwrap_or(0);
        b_pref.cmp(&a_pref)                                    // more preferred caps first
            .then(a.cost_tier.cmp(&b.cost_tier))               // cheaper first
            .then(registry.provider_headroom(&b.provider).cmp(&registry.provider_headroom(&a.provider))) // more headroom
    });

    Some(candidates[0].clone())
}
```

**Worked example:** Prompt `"review this auth middleware for hardcoded secrets"` → task class `security_audit` → required `{reasoning}`, max cost `MeteredPaid`, `paid_requires_approval = true`.

| Worker | Capabilities | Cost tier | Satisfies `{reasoning}`? | Within ceiling? | Selected? |
|--------|--------------|-----------|--------------------------|-----------------|-----------|
| `pi:nim` (ultra-550b) | {orchestrator, reasoning} | MeteredPaid | ✅ | ✅ (if approved) | Yes (if `--approve`) |
| `pi:nim` (bolt-e4b) | {coding, fast} | FreeTier | ❌ (no reasoning) | ✅ | No |
| `pi:groq` (llama-3.3-70b) | {fast} | FreeTier | ❌ | ✅ | No |
| `ollama` (qwen2.5-coder) | {coding, cheap} | Local | ❌ | ✅ | No |

Without `--approve`, no worker passes → receipt `abstention: PAID_APPROVAL_REQUIRED`. With `--approve`, `pi:nim` ultra-550b is selected for orchestration-grade reasoning.

---

### Pattern 3: Weighted Capability Scoring (Multi-Candidate Selection)

**Idea:** Instead of a hard filter, score every worker on capability fit and pick the top scorer. This supports graceful degradation when no worker perfectly matches (e.g., no vision worker available → pick best reasoning worker and note the gap in the receipt).

```rust
#[derive(Debug, Clone)]
pub struct CapabilityScore {
    pub worker_id: String,
    pub capability_match: f64,   // 0.0..1.0 = required caps satisfied / required total
    pub preferred_match: f64,    // 0.0..1.0 = preferred caps satisfied / preferred total
    pub cost_score: f64,         // higher = cheaper (Local=1.0, FreeTier=0.6, MeteredPaid=0.2)
    pub headroom_score: f64,     // 0.0..1.0 normalized RPM/inflight headroom
    pub latency_score: f64,      // higher = lower latency class
    pub total: f64,
}

fn score_worker(
    w: &CapableWorker,
    required: &HashSet<ModelCapability>,
    preferred: &HashSet<ModelCapability>,
    headroom: usize,
    max_headroom: usize,
) -> CapabilityScore {
    let req_total = required.len().max(1);
    let cap_match = required
        .iter()
        .filter(|c| w.capabilities.contains(*c))
        .count() as f64
        / req_total as f64;

    let pref_total = preferred.len().max(1);
    let pref_match = preferred
        .iter()
        .filter(|c| w.capabilities.contains(*c))
        .count() as f64
        / pref_total as f64;

    let cost_score = match w.cost_tier {
        KeyCostTier::Local => 1.0,
        KeyCostTier::FreeTier => 0.6,
        KeyCostTier::MeteredPaid => 0.2,
    };

    let headroom_score = if max_headroom > 0 {
        headroom as f64 / max_headroom as f64
    } else {
        0.0
    };

    let latency_score = match w.latency {
        LatencyClass::Low => 1.0,
        LatencyClass::Medium => 0.6,
        LatencyClass::High => 0.2,
    };

    // Weights: capability fit dominates; cost and headroom are tie-breakers.
    let total = 0.50 * cap_match
        + 0.20 * pref_match
        + 0.15 * cost_score
        + 0.10 * headroom_score
        + 0.05 * latency_score;

    CapabilityScore {
        worker_id: w.id.clone(),
        capability_match: cap_match,
        preferred_match: pref_match,
        cost_score,
        headroom_score,
        latency_score,
        total,
    }
}
```

**Selection rule:** Reject any worker with `capability_match < 1.0` when the task declares strict required capabilities (Pattern 2). When the task is exploratory (no hard requirements), pick `max total` and record `capability_match` in the receipt so the caller knows how well the model fits.

**Receipt integration (extend `ReceiptSelection`):**

```rust
pub struct ReceiptSelection {
    pub worker: String,
    pub model: Option<String>,
    pub capabilities: Vec<String>,          // NEW: capabilities this worker brings
    pub missing_capabilities: Vec<String>,  // NEW: required but not satisfied
    pub effort: Option<String>,
    pub gate: Option<String>,
    pub reason: String,
    pub capability_score: Option<f64>,      // NEW
}
```

---

### Pattern 4: Tiered Capability Fallback / Escalation Ladder

**Idea:** When the best capability-matched worker fails or is unavailable, escalate along a capability-preserving ladder rather than falling back to an arbitrary "next worker." Each tier keeps the same required capability but upgrades cost/quality.

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EscalationTier {
    /// Cheap/free worker with required capability
    Cheap,
    /// Paid worker with required capability
    Paid,
    /// Stronger model (orchestrator) with required capability
    Orchestrator,
    /// Human / owner approval required
    Abort,
}

pub struct EscalationPlan {
    pub task_class: String,
    pub required_capabilities: BTreeSet<ModelCapability>,
    pub tiers: Vec<EscalationTier>,
}

impl Default for EscalationPlan {
    fn default() -> Self {
        Self {
            task_class: "general_synthesis".into(),
            required_capabilities: ["fast"].into_iter().collect(),
            tiers: vec![EscalationTier::Cheap, EscalationTier::Paid, EscalationTier::Orchestrator],
        }
    }
}

/// Returns the first tier with an available worker, or Abort if none.
pub fn escalate(
    plan: &EscalationPlan,
    workers: &[CapableWorker],
    registry: &Registry,
    allow_paid: bool,
) -> Option<(EscalationTier, CapableWorker)> {
    for tier in &plan.tiers {
        let candidates: Vec<&CapableWorker> = workers
            .iter()
            .filter(|w| w.satisfies(&plan.required_capabilities))
            .filter(|w| match tier {
                EscalationTier::Cheap => matches!(w.cost_tier, KeyCostTier::Local | KeyCostTier::FreeTier),
                EscalationTier::Paid => allow_paid && w.cost_tier == KeyCostTier::MeteredPaid,
                EscalationTier::Orchestrator => {
                    allow_paid
                        && w.capabilities.contains(&ModelCapability::Orchestrator)
                }
                EscalationTier::Abort => false,
            })
            .filter(|w| registry.provider_headroom(&w.provider) > 0)
            .collect();

        if let Some(w) = candidates.into_iter().max_by_key(|w| {
            registry.provider_headroom(&w.provider)
        }) {
            return Some((tier.clone(), w.clone()));
        }
    }
    None
}
```

**Worked example:** Prompt `"write a Rust macro that generates SQL migrations"` → task `engineering_build`, required `{coding}`.

1. Tier `Cheap`: `pi:nim` bolt-e4b `{coding, fast}`, FreeTier → headroom OK → selected.
2. If bolt-e4b is on cooldown → Tier `Paid`: `pi:nim` ultra-550b `{orchestrator, reasoning}`, MeteredPaid → requires `--approve`; without approval, skip to Tier `Orchestrator` (same constraint, so also skipped) → receipt `abstention`.

This preserves the **coding** capability through every fallback instead of silently downgrading to a text-only fast model.

---

### Pattern 5: Cost-Aware Capability Selection (Cheap vs Premium per Capability)

**Idea:** For each capability, define a "cheap default" and a "premium default." The router starts with the cheap default and upgrades to premium only when the task's complexity tier or budget allows it.

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapabilityCostPolicy {
    /// capability -> cheap model id (free/local tier)
    pub cheap_default: BTreeMap<ModelCapability, String>,
    /// capability -> premium model id (paid / stronger)
    pub premium_default: BTreeMap<ModelCapability, String>,
    /// complexity tiers allowed to use premium
    pub premium_allowed: BTreeSet<ComplexityTier>,
}

impl Default for CapabilityCostPolicy {
    fn default() -> Self {
        Self {
            cheap_default: [
                (ModelCapability::Coding, "nvidia/nemotron-3.5-bolt-e4b".into()),
                (ModelCapability::Fast, "nvidia/nemotron-3.5-lightning-30b-a3b".into()),
                (ModelCapability::Reasoning, "nvidia/nemotron-3-nano-omni-30b-a3b-reasoning".into()),
                (ModelCapability::Vision, "nvidia/nemotron-3.5-super-vl-120b-a12b".into()),
                (ModelCapability::Orchestrator, "nvidia/nemotron-3-nano-omni-30b-a3b-reasoning".into()),
            ]
            .into_iter()
            .collect(),
            premium_default: [
                (ModelCapability::Coding, "nvidia/nemotron-3-ultra-550b-a55b".into()),
                (ModelCapability::Fast, "nvidia/nemotron-3-ultra-550b-a55b".into()),
                (ModelCapability::Reasoning, "nvidia/nemotron-3-ultra-550b-a55b".into()),
                (ModelCapability::Vision, "nvidia/nemotron-3-ultra-550b-a55b".into()),
                (ModelCapability::Orchestrator, "nvidia/nemotron-3-ultra-550b-a55b".into()),
            ]
            .into_iter()
            .collect(),
            premium_allowed: [
                ComplexityTier::Complex,
                ComplexityTier::Critical,
            ]
            .into_iter()
            .collect(),
        }
    }
}
```

**Decision flow:**

```
task_class → required capabilities
    │
    ├─ complexity = Trivial/Standard  → use cheap_default for each capability
    ├─ complexity = Complex/Critical  → if --approve & budget allows → premium_default
    └─ no cheap worker for a capability → fall back to premium (record in receipt)
```

Example: `"summarize this 2-page doc"` → `research_plan` → `{reasoning}` → complexity `Trivial` → cheap default `nemotron-3-nano-omni-30b-a3b-reasoning` (FreeTier).  
Example: `"architect a multi-region failover with trade-off analysis"` → `research_plan` → `{reasoning, orchestrator}` → complexity `Critical` → premium `nemotron-3-ultra-550b-a55b` (MeteredPaid, requires `--approve`).

---

### Pattern 6: Runtime Capability Discovery / Probe

**Idea:** Instead of hardcoding model capabilities in `known_provider()`, probe the provider's `/models` endpoint at discovery time and tag models by capability using a fingerprint table (model name prefix → capabilities). Unknown models get a "probe" capability set and are re-evaluated on next refresh.

```rust
pub fn probe_model_capabilities(model_id: &str) -> BTreeSet<ModelCapability> {
    let lower = model_id.to_ascii_lowercase();
    let mut caps = BTreeSet::new();

    // Vision fingerprints
    if lower.contains("vl") || lower.contains("vision") || lower.contains("nova-lite") {
        caps.insert(ModelCapability::Vision);
    }
    // Reasoning fingerprints
    if lower.contains("reasoning") || lower.contains("o1") || lower.contains("r1") {
        caps.insert(ModelCapability::Reasoning);
    }
    // Coding fingerprints
    if lower.contains("coder") || lower.contains("bolt") || lower.contains("code") {
        caps.insert(ModelCapability::Coding);
    }
    // Fast / lightweight fingerprints
    if lower.contains("lightning") || lower.contains("nano") || lower.contains("flash") {
        caps.insert(ModelCapability::Fast);
    }
    // Orchestrator / largest
    if lower.contains("ultra") || lower.contains("opus") || lower.contains("550b") {
        caps.insert(ModelCapability::Orchestrator);
    }

    // Default: every text model at least covers fast/synthesis
    if caps.is_empty() {
        caps.insert(ModelCapability::Fast);
    }
    caps
}
```

This plugs into `build_workers()` / `probe_provider_models()` (already in `discovery.rs`) so capabilities are discovered dynamically rather than hardcoded. A `probe_confidence: f64` field can flag low-confidence tags for receipt-level review.

---

## 4. Putting It Together: Example Routing Decision Trace

**Prompt:** *"Look at this architecture diagram and explain the failure mode, then generate the fix code."*

1. **Classify** (existing `cook_prompt`): task class `engineering_build`, complexity `Complex`.
2. **Derive capabilities** (Pattern 2 table): `engineering_build` → required `{coding}`, preferred `{fast}`, max cost `FreeTier`.
3. **Add intent-derived capability** (vision present because of "diagram"): add `{vision}` to required → required `{coding, vision}`.
4. **Filter workers** (Pattern 1 `satisfies`):
   - `pi:nim` super-vl-120b `{vision, reasoning}` FreeTier → ❌ missing `coding`
   - `pi:nim` bolt-e4b `{coding, fast}` FreeTier → ❌ missing `vision`
   - No worker satisfies `{coding, vision}` → `capability_match < 1.0`.
5. **Graceful degradation** (Pattern 3): pick top scorer. `super-vl-120b` gets vision + reasoning but no coding → receipt notes `missing_capabilities: ["coding"]`.
6. **Escalation** (Pattern 4): no single worker covers both → fanout option: dispatch vision analysis to `super-vl-120b`, then code fix to `bolt-e4b`, stitch results. Receipt `fanout_group` set.
7. **Receipt** (`ReceiptSelection`):
   ```json
   {
     "worker": "pi:nim",
     "model": "nvidia/nemotron-3.5-super-vl-120b-a12b",
     "capabilities": ["vision", "reasoning"],
     "missing_capabilities": ["coding"],
     "effort": "high",
     "gate": "build",
     "reason": "capability_match=0.5 · vision required by diagram intent; coding handled by fanout",
     "capability_score": 0.62
   }
   ```

---

## 5. Recommended Migration Path for Lingonberry

| Phase | Change | Files touched |
|-------|--------|---------------|
| **1** | Add `ModelCapability` enum, `CapabilityProfile`, `CapableWorker` structs; capability config JSON loader | `types.rs`, new `capabilities.rs` |
| **2** | Add `TaskCapabilityMap` (Pattern 2) + `CapabilityCostPolicy` (Pattern 5) with defaults matching the current routing rules (`engineering_build` → `pi:nim:bolt`, `security_audit` → `pi:nim:ultra`, etc.) | `agents.rs`, new `routing_policy.rs` |
| **3** | Rewrite selection in `route_prompt_with_budget()` to filter by `satisfies(required)` before headroom scoring; extend `ReceiptSelection` with capabilities/missing/score | `agents.rs` |
| **4** | Wire `probe_model_capabilities()` into `build_workers()` / `probe_provider_models()` so capabilities are discovered, not hardcoded | `discovery.rs` |
| **5** | Extend `/api/capabilities` (server.rs:1826) to return per-provider model capability profiles | `server.rs` |
| **6** | Deprecate `known_provider()` hardcoded model IDs in favor of capability config (keep as fallback) | `discovery.rs` |

---

## 6. Trade-offs

| Pattern | Pros | Cons |
|---------|------|------|
| **1. Capability-tagged workers** | Explicit, auditable; model IDs become metadata | Requires maintaining capability tags per model |
| **2. Task → capability table** | Declarative policy; no source edits for new task types | Table can grow; needs validation that required ⊆ available |
| **3. Weighted scoring** | Graceful degradation; no hard abstentions | Harder to explain *why* a model was picked; needs receipt transparency |
| **4. Tiered escalation** | Capability preserved through fallbacks; cost control | More round-trips if first tier fails; fanout complexity |
| **5. Cost-aware cheap/premium** | Cost discipline by default; premium only when justified | Requires complexity tier + budget context at route time |
| **6. Runtime discovery** | No hardcoded IDs; adapts to new models automatically | Fingerprint heuristics can mis-tag; needs confidence scoring |

---

## 7. References

- `core/src/discovery.rs` — `known_provider()`, `build_workers()`, `probe_provider_models()` (current hardcoded model map)
- `core/src/agents.rs` — `route_prompt_with_budget()`, `cook_prompt()`, `classify_complexity()`, `preference_score()` (current routing)
- `core/src/types.rs` — `DiscoveredWorker`, `KeyCostTier`, `ReceiptSelection`
- `core/src/registry.rs` — `Registry`, `provider_headroom()`, key leasing
- `core/src/config.rs` — `Config`, `key_tiers`, `paid_keys_require_approval`
- `core/src/server.rs:1826` — `get_capabilities()` (existing endpoint to extend)
- Lingonberry AGENTS.md — routing rules: `engineering_build`, `debug_fix` → `pi:nim:bolt`; `security_audit`, `research_plan` → `pi:nim:ultra`; default → `pi:nim:bolt`
