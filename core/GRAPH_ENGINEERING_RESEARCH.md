# Research: Graph Engineering Primitives for Agent Orchestration

**Project:** Lingonberry Router (`core/`, Rust, `lingonberry-core`)
**Objective:** Add graph-engineering primitives (task DAG construction, dependency resolution, critical path calculation, Mermaid/GraphViz export) built on `petgraph`, and integrate them with the existing fanout/swarm orchestration primitives.
**Status:** Research findings with concrete patterns, API sketches, and integration plan.

---

## 1. Source of Truth

The following files were examined as authoritative sources:

| File | Role |
|------|------|
| `core/src/types.rs` | `Run`, `RunState`, `ReceiptDependencies` (parent/child/fanout_group), `LiveWorker` |
| `core/src/swarm.rs` | `SwarmCoordinator` — bounded semaphore, path leases, merge queue |
| `core/src/server.rs:2400` | `post_fanout` — parallel dispatch across workers under one `fanout_group` |
| `core/src/main.rs:74` | `Commands::Fanout` — CLI fanout entry point |
| `core/src/storage.rs:77` | `fanout_group TEXT` column + run dependency persistence |
| `core/src/discovery.rs` | `known_provider()` / `build_workers()` — worker catalogue |
| `AGENTS.md` | Orchestration primitives: fanout, worktree, gates, receipts, overnight, swarm |

---

## 2. Library Evaluation: petgraph

**Chosen:** `petgraph = "0.8"` (confirmed available on crates.io).

| Criterion | petgraph | Notes |
|-----------|----------|-------|
| Maturity | Stable, 0.8.x, widely used | Actively maintained, no breaking churn |
| Graph types | `DiGraph`, `DiGraphStable`, `Graph` | `DiGraph` (node/edge indices stable) fits DAG work |
| Algorithms | `toposort`, `is_cyclic_directed`, `dijkstra`, `floyd_warshall`, `dfs`, `bfs` | Covers all primitives needed |
| Dependency footprint | Small, no_std optional | Good fit for a binary that already pulls tokio/axum |
| Serialization | `NodeIndex`/`EdgeIndex` are `Copy` + serializable via serde feature | Easy to persist DAG snapshots to SQLite |
| Alternatives considered | `petgraph-stable`, `graphlib`, `rustworkx` | petgraph is the idiomatic Rust choice; rustworkx is heavier and Python-leaning |

**Not selected:** custom adjacency-list (`Vec<Vec<NodeIndex>>`) — reinvents cycle detection/topo sort and is error-prone at 50-agent swarm scale.

---

## 3. Data Model

A task graph is a directed acyclic graph where:

- **Node** = one `Run`-like task (`id`, `label`, `worker`, `duration_estimate_ms`, `state`)
- **Edge** = dependency `prerequisite -> dependent`, with optional weight (`latency_ms`, `data_transfer_bytes`, `dependency_type`)

```rust
use petgraph::graph::{DiGraph, NodeIndex};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskNode {
    pub id: String,           // lingonberry run_id
    pub label: String,
    pub worker: String,       // e.g. "pi:nim:bolt"
    pub duration_ms: u64,     // estimate (used by critical path)
    pub state: RunState,      // queued | running | done | failed | blocked
    pub gate: Option<String>, // --gate test|build|gitleaks|custom
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskEdge {
    pub kind: DependencyKind, // hard | soft | data
    pub latency_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DependencyKind {
    Hard,   // dependent cannot start until prerequisite finishes
    Soft,   // preferred ordering, not enforced
    Data,   // prerequisite output is input to dependent
}

pub struct TaskGraph {
    pub graph: DiGraph<TaskNode, TaskEdge>,
    pub index: std::collections::HashMap<String, NodeIndex>, // run_id -> node
}
```

`petgraph` `NodeIndex` is `Copy` and dense-indexed, which makes lookups O(1) and keeps memory compact for the 50-node swarm case.

---

## 4. Primitive 1: Task DAG Construction

### Add node
`graph.add_node(TaskNode {...})`, register `id -> NodeIndex` in the side map.

### Add edge with cycle guard
Before inserting `prereq -> dependent`, tentatively add the edge and run `petgraph::algo::is_cyclic_directed(&graph)`. If cyclic, roll back and return an error. This prevents a task from (transitively) depending on itself — a common fanout misconfiguration.

```rust
impl TaskGraph {
    pub fn add_dependency(&mut self, prereq: &str, dependent: &str) -> Result<(), String> {
        let a = *self.index.get(prereq).ok_or("missing prereq")?;
        let b = *self.index.get(dependent).ok_or("missing dependent")?;
        self.graph.add_edge(a, b, TaskEdge { kind: DependencyKind::Hard, latency_ms: 0 });
        if is_cyclic_directed(&self.graph) {
            self.graph.remove_edge(
                self.graph.find_edge(a, b).ok_or("edge lost")?,
            );
            return Err(format!("dependency {prereq} -> {dependent} creates a cycle"));
        }
        Ok(())
    }
}
```

### Ready-set (frontier) computation
A node is *ready* when all its incoming-edge predecessors are `done`. This is the core of the fanout dispatch loop:

```rust
pub fn ready_nodes(&self) -> Vec<NodeIndex> {
    self.graph.node_indices().filter(|&ni| {
        self.graph
            .edges_directed(ni, Direction::Incoming)
            .all(|e| self.graph[e.source()].state == RunState::Done)
    }).collect()
}
```

---

## 5. Primitive 2: Dependency Resolution

| Problem | petgraph primitive | Complexity |
|---------|-------------------|------------|
| Cycle detection | `is_cyclic_directed(&g)` | O(V + E) |
| Topological order | `toposort(&g, None)` | O(V + E) |
| Levelization (parallel layers) | Repeated `toposort` on remaining nodes, or BFS by longest-path depth | O(V + E) per layer |
| Reachability / descendants | `petgraph::visit::Dfs` from a node | O(V + E) |

### Topological sort (execution order)
```rust
use petgraph::algo::toposort;
let order = toposort(&self.graph, None)
    .map_err(|_| "graph has a cycle")?; // Vec<NodeIndex> in dependency order
```

### Levelization (fanout layers)
For fanout integration we want *layers*: all nodes with no unmet predecessors run in parallel, then the next layer. Compute each node's depth = 1 + max depth of predecessors over topological order; nodes sharing a depth form a parallel fanout batch.

This maps directly onto `post_fanout`: each layer becomes one `fanout_group` dispatch, and within a layer every node is independent (can run on different workers).

---

## 6. Primitive 3: Critical Path Calculation

The critical path = longest path through the DAG where node weight = `duration_ms`. petgraph does not ship a longest-path routine (it has Dijkstra/floyd_warshall for shortest paths), so we compute it with a two-pass dynamic program over `toposort` order:

1. **Forward pass (earliest):** `est[n] = max(eft[p] for p in predecessors)`, `eft[n] = est[n] + duration[n]`
2. **Backward pass (latest):** `lft[n] = min(lst[s] for s in successors)`, `lst[n] = lft[n] - duration[n]` (sinks use makespan)
3. **Slack:** `slack[n] = lst[n] - est[n]`; critical iff `slack == 0`

```rust
pub fn critical_path(&self) -> CriticalPathResult {
    let order = toposort(&self.graph, None).ok()?; // DAG guaranteed at construction
    let mut eft = HashMap::new();
    for ni in &order {
        let node = &self.graph[*ni];
        let est: u64 = self.graph
            .edges_directed(*ni, Direction::Incoming)
            .map(|e| eft[&e.source()])
            .collect::<Vec<_>>().into_iter().max().unwrap_or(0);
        eft.insert(*ni, est + node.duration_ms);
    }
    let makespan = *eft.values().max().unwrap_or(&0);

    let mut lst = HashMap::new();
    for ni in order.iter().rev() {
        let node = &self.graph[*ni];
        let lft: u64 = self.graph
            .edges_directed(*ni, Direction::Outgoing)
            .map(|e| lst[&e.target()])
            .collect::<Vec<_>>().into_iter().min().unwrap_or(makespan);
        lst.insert(*ni, lft - node.duration_ms);
    }

    let mut path = Vec::new();
    for ni in self.graph.node_indices() {
        let n = &self.graph[ni];
        let est: u64 = self.graph
            .edges_directed(ni, Direction::Incoming)
            .map(|e| eft[&e.source()])
            .collect::<Vec<_>>().into_iter().max().unwrap_or(0);
        let slack = lst[&ni] - est;
        if slack == 0 { path.push(n.id.clone()); }
    }
    CriticalPathResult { makespan_ms: makespan, critical_ids: path }
}
```

**Why this matters for Lingonberry:** the critical path tells the operator the minimum wall-clock time for a fanout swarm even with infinite workers. Nodes on it should get the orchestrator worker (`pi:nim:ultra`) and the highest swarm semaphore priority; non-critical nodes can be delayed to respect RPM limits.

---

## 7. Primitive 4: Mermaid / GraphViz Export

### Mermaid (`graph TD`)
Useful for the `/api/graph/export` endpoint and CLI `lingonberry-core graph export --format mermaid`.

```rust
pub fn to_mermaid(&self) -> String {
    let mut out = String::from("graph TD;\n");
    for ni in self.graph.node_indices() {
        let n = &self.graph[ni];
        let style = match n.state {
            RunState::Done => "classDef done fill:#9f9,stroke:#333;",
            RunState::Running => "classDef running fill:#ff9,stroke:#333;",
            RunState::Failed => "classDef failed fill:#f99,stroke:#333;",
            RunState::Queued | RunState::Blocked => "classDef queued fill:#ddd,stroke:#333;",
            _ => "",
        };
        out.push_str(&format!("  {}[\"{} {}\"];\n", n.id, n.label, n.worker));
        if !style.is_empty() { out.push_str(&format!("  class {} {};\n", n.id, style.trim_end_matches(';'))); }
    }
    for e in self.graph.edge_indices() {
        let (s, t) = self.graph.edge_endpoints(e).unwrap();
        out.push_str(&format!("  {} --> {};\n", self.graph[s].id, self.graph[t].id));
    }
    out
}
```

Example output:
```mermaid
graph TD;
  a["A parse pi:nim:bolt"];
  b["B lint pi:nim:bolt"];
  c["C tests pi:nim:nano"];
  d["D build pi:nim:bolt"];
  e["E deploy pi:nim:ultra"];
  a --> c;
  b --> c;
  c --> d;
  d --> e;
```

### GraphViz DOT
Useful for offline diagram generation (`dot -Tpng`) and CI artifacts:

```rust
pub fn to_dot(&self) -> String {
    let mut out = String::from("digraph TaskGraph {\n  rankdir=TB;\n  node [shape=box];\n");
    for ni in self.graph.node_indices() {
        let n = &self.graph[ni];
        out.push_str(&format!("  \"{}\" [label=\"{}\\n{}\"];\n", n.id, n.label, n.worker));
    }
    for e in self.graph.edge_indices() {
        let (s, t) = self.graph.edge_endpoints(e).unwrap();
        out.push_str(&format!("  \"{}\" -> \"{}\";\n", self.graph[s].id, self.graph[t].id));
    }
    out.push('}');
    out
}
```

Both exports are read-only and safe to expose on the loopback server.

---

## 8. Integration with fanout / swarm

This is the core integration story. Today fanout dispatches N prompts in parallel with no dependency model; swarm bounds concurrency via a semaphore and guards file mutations via path leases. The DAG primitives layer on top as follows:

### 8.1 fanout_group as a DAG layer
Each `fanout_group` (currently a random 6-char id) becomes a graph layer. A `fanout` call with multiple prompts that have explicit dependencies (e.g., "tests depend on lint") constructs one `TaskGraph`, levels it, and dispatches each level as its own fanout batch. Runs within a level keep the same `fanout_group`; runs across levels get a `parent_run_id` link recorded in `ReceiptDependencies`.

### 8.2 Swarm semaphore gates the ready set
Instead of dispatching all ready nodes at once, the execution loop:
1. Computes `ready_nodes()` from the graph.
2. Acquires swarm worker slots (`acquire_worker_slot()`) up to `max_concurrent`.
3. Dispatches only as many ready runs as slots allow.
4. On run completion, marks the node `Done` and recomputes the ready set.

This gives back-pressure: a 50-agent swarm never submits more work than the semaphore allows, and dependencies are respected.

### 8.3 Path leases as resource edges
Two runs touching overlapping globs (`globs_overlap`) cannot run concurrently even if both are ready. Treat lease conflicts as *soft edges* in the graph: if two ready nodes share a path lease, serialize them (the later one waits on the earlier's `Done`). This unifies swarm's lease logic with the DAG scheduler.

### 8.4 Gates as node attributes
`Run.gate` (`test|build|gitleaks|custom`) becomes a node annotation. A node only transitions `Running -> Done` when its gate passes; a failed gate marks the node `Failed` and all transitive successors `Blocked` (propagated via DFS over outgoing edges).

### 8.5 Receipt wiring
`ReceiptDependencies { parent_run_id, fanout_group, child_run_ids, ... }` already exists. The graph populates `child_run_ids` from outgoing edges and `parent_run_id` from incoming edges, giving cryptographic receipts a real dependency trail.

---

## 9. Proposed Module: `core/src/graph.rs`

```
core/src/graph.rs            — TaskGraph + 4 primitives + export
core/src/graph_scheduler.rs  — ready-set + swarm slot gating loop
```

New Cargo dependency:
```toml
[dependencies]
petgraph = "0.8"
```

Proposed CLI:
```
lingonberry-core graph build <dsl-file>       # construct DAG from YAML/JSON
lingonberry-core graph export --format mermaid|dot  # emit diagram
lingonberry-core graph critical-path          # print makespan + critical ids
lingonberry-core graph run --gate test        # execute DAG via swarm scheduler
```

Proposed HTTP endpoints (loopback):
- `POST /api/graph/build` — build + persist DAG, return graph_id
- `GET /api/graph/:id/export?format=mermaid\|dot`
- `GET /api/graph/:id/critical-path`
- `POST /api/graph/:id/run` — execute through swarm scheduler

---

## 10. Recommendations & Next Steps

1. **Add `petgraph = "0.8"` to `core/Cargo.toml`** (already confirmed on crates.io).
2. **Create `core/src/graph.rs`** with `TaskGraph`, the four primitives, and Mermaid/DOT exporters (sketches in §4–§7 use the petgraph 0.8 API).
3. **Create `core/src/graph_scheduler.rs`** wiring `ready_nodes()` to `SwarmCoordinator::acquire_worker_slot()` and `dispatch_run_async`, gated by path leases.
4. **Extend `Run`/`ReceiptDependencies`** persistence: store the graph as JSON in a new `task_graphs` table (run_id, graph_json, created_at) so receipts can reconstruct dependencies.
5. **Add CLI subcommands + HTTP endpoints** above; gate paid-worker dispatch behind `--approve` as today.
6. **Tests:** cycle rejection, topological order, critical path on a known diamond graph, export round-trip, lease-conflict serialization.

No gate is planned for this research task; implementation can proceed directly to step 1.

---

## Appendix: petgraph API reference used

- `petgraph::graph::DiGraph<N, E>` — directed graph, stable node/edge indices
- `DiGraph::add_node(N) -> NodeIndex`, `add_edge(NodeIndex, NodeIndex, E) -> EdgeIndex`
- `graph.edges_directed(node, Direction::Incoming/Outgoing)` — incident edges
- `graph.edge_endpoints(EdgeIndex) -> Option<(NodeIndex, NodeIndex)>`
- `petgraph::algo::toposort(&g, None) -> Result<Vec<NodeIndex>, Cycle>`
- `petgraph::algo::is_cyclic_directed(&g) -> bool`
- `petgraph::visit::Dfs::empty(&g, start).iter(&g)` — reachability/descendants
- `NodeIndex`/`EdgeIndex` are `Copy`, `Eq`, `Hash`, and serde-serializable
