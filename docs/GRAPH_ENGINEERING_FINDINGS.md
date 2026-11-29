# Lingonberry Router: Graph Engineering & Orchestration Gap Analysis

**Date**: 2026-11-29  
**Status**: Research complete, ready for studio implementation  
**Context**: Verified lingonberry router working (doctor/discover/route/run all pass). Researching graph engineering patterns to evolve from sequential fanout to true multi-agent graph orchestration.

---

## Executive Summary

Lingonberry has **solid infrastructure** (swarm coordination, path leases, merge queue, RPM-aware key pool, Kiro spec engine with DAG tasks) but **lacks a general-purpose graph orchestration layer**. Today it runs:
- **Single tasks** via `run` (routes to best worker, executes, gates, merges)
- **Fixed 3-branch fanout** via `fanout` (Architecture/Tests/Security round-robin)
- **Spec-driven DAGs** via `post_spec_run` (wave-based, linear per wave, no conditional edges, no cycles, no human checkpoints)

**Gap**: No way to define arbitrary graphs (nodes + edges + conditions + cycles) and execute them with proper identity, observability, and resumability — the core of "graph engineering" per TrueFoundry/Azure/LangGraph patterns.

---

## Current Architecture Inventory

### What Works (Verified)
| Component | Capability | Location |
|-----------|------------|----------|
| **SwarmCoordinator** | Semaphore-bounded workers (configurable max), path lease locks (glob overlap), serial rebase-merge queue | `swarm.rs` |
| **Registry** | Per-key RPM windows (sliding 60s), inflight caps (3), cooldown on failure (60s), LRU key spread, provider-level caps (NIM=40) | `registry.rs` |
| **Fanout** | Spawns 3 fixed branches across workers round-robin, shares fanout_group ID | `server.rs:2460-2511` |
| **Spec Engine** | Kiro 3-artifact (Requirements→Design→Tasks DAG), SHA-256 signature verification, zero-token diff scope guard, wave-based tasks | `spec_engine.rs` |
| **MCP Server** | Exposes `route`, `discover`, `snapshot`, `self_config` tools | `server.rs:3300+` |
| **Worktree Isolation** | Git worktree per run, diff scope guard, merge queue | `harness.rs` + `swarm.rs` |

### Key Data Structures
```rust
// SpecWaveTask (spec_engine.rs:14-21)
pub struct SpecWaveTask {
    pub task_id: String,
    pub wave: u16,                    // sequential waves only
    pub title: String,
    pub path_globs: Vec<String>,      // file scope per task
    pub gate_cmd: String,             // verification gate
    pub status: String,               // pending|running|done|failed|blocked
}

// Registry key state (registry.rs:11-21)
pub struct KeyState {
    pub name: String,
    pub provider: String,
    pub cost_tier: KeyCostTier,
    pub cooling_until: f64,           // cooldown timestamp
    pub inflight: usize,              // current concurrent
    pub window: Vec<f64>,             // request timestamps (60s sliding)
    // ...
}
```

---

## Graph Engineering Patterns (Research Synthesis)

### Layer Model (TrueFoundry)
| Layer | Controls | Example |
|-------|----------|---------|
| Prompt | One model response | Single answer instructions |
| Context | What model sees | Retrieval, memory, budget |
| Loop | One agent's cycle | Plan, act, check, stop |
| **Graph** | **How agents/tools work together** | **Who hands to whom, retries, approvals** |

### Core Patterns (Azure + TrueFoundry + LangGraph + Strands)

| Pattern | When | Lingonberry Today |
|---------|------|-------------------|
| **Sequential** | Linear dependencies, progressive refinement | Spec waves (linear per wave) |
| **Concurrent/Fan-out** | Independent parallel branches | Fixed 3-branch fanout only |
| **Conditional/Routing** | Dynamic next step based on output | ❌ No conditional edges |
| **Cycles/Retry** | Failed gate → back to maker | ❌ No cyclic graphs |
| **Human Checkpoint** | Risky steps need approval | Spec approval only (coarse) |
| **Handoff/Triage** | Dynamic delegation to specialist | Router picks one worker only |
| **Magentic/Task-Ledger** | Open-ended, dynamic plan building | ❌ No dynamic task graph |

### Production Requirements (TrueFoundry Checklist)
1. ✅ **Node identity** — Workers have IDs, but no per-node virtual accounts
2. ❌ **Graph/run/node IDs on every call** — Not propagated to provider proxy
3. ❌ **Actual executed graph recorded** — Only spec design stored
4. ❌ **Orchestration ↔ gateway trace linking** — No shared metadata
4. ❌ **Per-node budgets/rate limits** — Only provider-level RPM
5. ❌ **Edge-level human approval** — Only spec-level
6. ❌ **Model swap without code change** — Worker model fixed at registration

---

## Lingonberry-Specific Gaps

### 1. No GraphBuilder API
- **Today**: DAG defined only via markdown spec file → `post_spec_create` → `post_spec_approve` → `post_spec_run`
- **Needed**: Programmatic `GraphBuilder` (like Strands/LangGraph) to define nodes/edges/conditions at runtime

### 2. No Conditional Edges
- **Today**: `SpecWaveTask` has fixed `wave` ordering; all tasks in wave run in parallel, next wave waits for all
- **Needed**: `condition: Option<String>` on edges (e.g., `output_contains("PASS")`, `gate_passed`, custom predicate)

### 3. No Cyclic Graph Support
- **Today**: Waves are strictly forward (wave 1 → 2 → 3); no back-edges
- **Needed**: `max_iterations` per cycle, `retry_on_failure` edge flag, cycle detection

### 4. No Human Checkpoint Nodes
- **Today**: `overnight` tickets for whole runs; no edge-level approval
- **Needed**: `HumanInTheLoop` node type with `approve/reject/modify` actions, persisted to SQLite

### 5. No Nested Graphs
- **Today**: Spec can be invoked as a task but not composed as a node in another graph
- **Needed**: `Graph` as node type (composite pattern)

### 6. No Graph Metadata Propagation
- **Today**: Provider calls via pi-rust proxy lack `graph_id`/`run_id`/`node_id`
- **Needed**: Headers on `/v1/chat/completions` proxy: `X-Lingonberry-Graph`, `X-Lingonberry-Run`, `X-Lingonberry-Node`

### 7. No Checkpointer/Resume
- **Today**: Runs stored but no graph execution state checkpointing
- **Needed**: Persist `GraphState` (completed nodes, pending edges, variable bindings) to SQLite for crash resume

---

## RPM Limit Issue Analysis

**User reported**: "429 Too Many Requests despite 40 RPM per key, barely any calls"

**Root Cause Candidates** (in order of likelihood):

1. **Multiple lingonberry-core processes** — Registry is in-memory per process. If you run `lingonberry-core serve` + CLI `lingonberry-core run` + another session, each has independent RPM windows → aggregate exceeds NVIDIA's actual limit.

2. **NVIDIA API stricter than configured** — `provider_rpm.nim: 40` is lingonberry's internal cap; NVIDIA may enforce lower (e.g., 20 RPM) or have burst limits.

3. **Key sharing across sessions** — 5 NIM keys pooled; other agents (omp, cursor, etc.) using same keys via pi-rust or direct API.

4. **Window sync lag** — `window.retain(|t| now - *t <= 60.0)` runs on `lease_key_in`; rapid bursts between cleanup calls can overshoot.

**Verification Commands**:
```bash
# Check actual NVIDIA limits
curl -s https://integrate.api.nvidia.com/v1/models | jq '.data[].owned_by'

# Monitor key usage in real-time
lingonberry-core doctor  # shows key status

# Check for multiple router processes
ps aux | grep lingonberry
```

**Fix Options**:
- **Single router process** (run `serve` once, all clients use HTTP/MCP)
- **Distributed rate limiter** (Redis-backed RPM window shared across processes)
- **Lower configured RPM** to 20-30 with headroom
- **Add provider-level `x-ratelimit-*` header parsing** to sync with actual API limits

---

## Recommended Implementation Plan

### Phase 1: GraphBuilder API (Core)
**Files**: `spec_engine.rs`, new `graph_builder.rs`

```rust
// New types
pub struct GraphBuilder {
    nodes: BTreeMap<String, GraphNode>,
    edges: Vec<GraphEdge>,
    entry_points: Vec<String>,
}

pub enum GraphNode {
    Agent { worker_id: String, prompt_template: String },
    HumanCheckpoint { question: String, options: Vec<String> },
    Custom { fn_name: String, input_schema: Value, output_schema: Value },
    NestedGraph { graph_id: String },
}

pub struct GraphEdge {
    from: String,
    to: String,
    condition: Option<EdgeCondition>,  // "gate_passed" | "output_contains(x)" | "always"
}

pub enum EdgeCondition {
    Always,
    GatePassed,
    OutputContains(String),
    CustomPredicate(String),  // JS/Python expr via eval crate
}
```

**Compilation**: `builder.build()` → `GraphSpec` (serializable, stores in SQLite with SHA-256 digest)

### Phase 2: Graph Executor
**Files**: `server.rs` (new `post_graph_run`), `graph_executor.rs`

- Topological sort with cycle detection
- Wave execution with conditional edge evaluation
- Checkpoint after each node (persist `GraphExecutionState`)
- Human checkpoint pauses execution, stores continuation token
- Metadata propagation: inject `graph_id`/`run_id`/`node_id` headers to pi-rust proxy

### Phase 3: Observability & Governance
- Per-node cost/latency tracking (extend `Run` with `node_id`)
- Budget enforcement per graph/node (extend `Registry` with graph-scoped limits)
- MCP tool `graph_run` + `graph_resume` + `graph_status`

### Phase 4: Studio Integration
- Visual graph editor (nodes/edges canvas)
- One-click deploy → `GraphSpec` stored, approved, runnable
- Live execution trace with node status (pending/running/done/failed/paused)

---

## Handoff to Studio: Action Items

### Immediate (This Session)
- [ ] Document RPM fix decision (single router process vs Redis limiter)
- [ ] Create `GraphBuilder` types in `spec_engine.rs`
- [ ] Add `GraphSpec` storage to `storage.rs` (SQLite table)

### Studio Session 1
- [ ] Implement `GraphBuilder` API (Rust)
- [ ] Add `post_graph_run` HTTP endpoint + MCP tool
- [ ] Add graph metadata headers to pi-rust proxy (`proxy_provider_chat`)

### Studio Session 2
- [ ] Implement graph executor with topological sort + checkpointing
- [ ] Add `HumanCheckpoint` node type + resume endpoint
- [ ] Visual graph editor in Tauri UI

### Studio Session 3
- [ ] Per-node budgets + rate limits
- [ ] Observability dashboard (graph/run/node drill-down)
- [ ] Integration tests: cyclic retry, conditional fan-out, nested graph

---

## Questions for Owner (Resolved per ATQ)

| # | Question | Answer |
|---|----------|--------|
| 1 | Biggest pain point | Agents run sequentially; nothing happens when owner away |
| 2 | GraphBuilder API now? | No |
| 3 | MCP `run` accepts graph def? | No |
| 4 | Propagate graph/run/node IDs to proxy? | **Yes** |

---

## Appendix: Key Files to Modify

| File | Purpose |
|------|---------|
| `spec_engine.rs` | Add `GraphBuilder`, `GraphNode`, `GraphEdge`, `GraphSpec`, `GraphExecutionState` |
| `storage.rs` | Add `graph_specs`, `graph_executions` tables |
| `server.rs` | Add `post_graph_run`, `post_graph_resume`, `get_graph_status` endpoints |
| `agents.rs` | Modify `proxy_provider_chat` to inject `X-Lingonberry-*` headers |
| `registry.rs` | Add graph-scoped budget tracking (optional Phase 3) |
| `swarm.rs` | No changes needed (reuse existing lease/merge) |
| `harness.rs` | No changes needed (reuse worktree/gate) |

---

## References

1. TrueFoundry: [Graph Engineering for AI Agents](https://www.truefoundry.com/blog/graph-engineering-enterprise-guide) (2026-07, updated 2026-11)
2. Azure: [AI Agent Orchestration Patterns](https://learn.microsoft.com/en-us/azure/architecture/ai-ml/guide/ai-agent-design-patterns) (2026-09)
3. LangGraph: [Workflows and Agents](https://docs.langchain.com/oss/python/langgraph/workflows-agents) (2026)
4. Strands Agents: [Graph Multi-Agent Pattern](https://strandsagents.com/docs/user-guide/sdk/multi-agent/graph) (2026)
5. arXiv:2608.21156v2 — "Graph Engineering for Multi-Agent Systems: A Survey" (2026-08)