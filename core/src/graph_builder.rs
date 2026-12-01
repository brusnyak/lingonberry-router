use crate::types::{
    CognitiveMode, CriticalPathNodeMetric, CriticalPathSummary, EdgeCondition, GraphEdge,
    GraphNode, GraphNodeKind, GraphSpec,
};
use anyhow::{bail, Result};
use chrono::Utc;
use petgraph::algo::toposort;
use petgraph::graph::{DiGraph, NodeIndex};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use uuid::Uuid;

pub struct GraphBuilder {
    id: String,
    name: String,
    description: String,
    nodes: Vec<GraphNode>,
    edges: Vec<GraphEdge>,
    max_global_iterations: usize,
}

impl GraphBuilder {
    pub fn new(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            id: format!("graph-{}", &Uuid::new_v4().to_string()[..8]),
            name: name.into(),
            description: description.into(),
            nodes: Vec::new(),
            edges: Vec::new(),
            max_global_iterations: 12,
        }
    }

    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = id.into();
        self
    }

    pub fn with_max_global_iterations(mut self, max_iters: usize) -> Self {
        self.max_global_iterations = max_iters.clamp(1, 50);
        self
    }

    pub fn add_node(mut self, node: GraphNode) -> Self {
        self.nodes.push(node);
        self
    }

    pub fn add_edge(mut self, edge: GraphEdge) -> Self {
        self.edges.push(edge);
        self
    }

    pub fn build(self) -> Result<GraphSpec> {
        validate_and_finalize_graph(
            self.id,
            self.name,
            self.description,
            self.nodes,
            self.edges,
            self.max_global_iterations,
        )
    }
}

pub fn validate_and_finalize_graph(
    id: String,
    name: String,
    description: String,
    nodes: Vec<GraphNode>,
    edges: Vec<GraphEdge>,
    max_global_iterations: usize,
) -> Result<GraphSpec> {
    if name.trim().is_empty() {
        bail!("graph name cannot be empty");
    }
    if nodes.is_empty() {
        bail!("graph must contain at least one node");
    }

    let mut seen_ids = BTreeSet::new();
    for n in &nodes {
        if n.id.trim().is_empty() {
            bail!("node id cannot be empty");
        }
        if !seen_ids.insert(n.id.clone()) {
            bail!("duplicate node id '{}'", n.id);
        }
    }

    for e in &edges {
        if !seen_ids.contains(&e.from) {
            bail!("edge references unknown source node '{}'", e.from);
        }
        if !seen_ids.contains(&e.to) {
            bail!("edge references unknown target node '{}'", e.to);
        }
        if matches!(e.condition, EdgeCondition::OnFailureRetry) && e.max_iterations == 0 {
            bail!(
                "retry edge '{} -> {}' must specify max_iterations >= 1",
                e.from,
                e.to
            );
        }
    }

    // Build petgraph DAG from forward (non-retry) edges and reject cycles in forward topology.
    let mut forward_dag = DiGraph::<String, ()>::new();
    let mut idx_map: HashMap<String, NodeIndex> = HashMap::new();
    for n in &nodes {
        let idx = forward_dag.add_node(n.id.clone());
        idx_map.insert(n.id.clone(), idx);
    }
    for e in &edges {
        if !matches!(e.condition, EdgeCondition::OnFailureRetry) {
            if let (Some(&u), Some(&v)) = (idx_map.get(&e.from), idx_map.get(&e.to)) {
                forward_dag.add_edge(u, v, ());
            }
        }
    }
    if let Err(cycle) = toposort(&forward_dag, None) {
        let id_str = &forward_dag[cycle.node_id()];
        bail!(
            "unbounded cycle detected in forward DAG involving node '{id_str}': back-edges must use EdgeCondition::OnFailureRetry with max_iterations >= 1"
        );
    }

    // Also inspect full graph including retry edges: every cycle must contain a bounded retry edge.
    let mut adj: BTreeMap<&str, Vec<&GraphEdge>> = BTreeMap::new();
    for e in &edges {
        adj.entry(e.from.as_str()).or_default().push(e);
    }

    for start in &nodes {
        let mut queue: VecDeque<(&str, Vec<&GraphEdge>)> = VecDeque::new();
        let mut visited: BTreeSet<&str> = BTreeSet::new();
        if let Some(out) = adj.get(start.id.as_str()) {
            for edge in out {
                queue.push_back((edge.to.as_str(), vec![edge]));
            }
        }
        while let Some((cur, path)) = queue.pop_front() {
            if cur == start.id.as_str() {
                let has_bounded_retry = path.iter().any(|edge| {
                    matches!(edge.condition, EdgeCondition::OnFailureRetry)
                        && edge.max_iterations > 0
                });
                if !has_bounded_retry {
                    bail!(
                        "unbounded cycle detected involving node '{}': cyclic back-edges must use EdgeCondition::OnFailureRetry with max_iterations >= 1",
                        start.id
                    );
                }
                continue;
            }
            if visited.insert(cur) {
                if let Some(out) = adj.get(cur) {
                    for edge in out {
                        let mut next_path = path.clone();
                        next_path.push(edge);
                        queue.push_back((edge.to.as_str(), next_path));
                    }
                }
            }
        }
    }

    let digest = compute_graph_digest(&id, &name, &nodes, &edges);

    Ok(GraphSpec {
        id,
        name,
        description,
        created_at: Utc::now().to_rfc3339(),
        sha256_digest: digest,
        max_global_iterations: max_global_iterations.clamp(1, 50),
        nodes,
        edges,
    })
}

pub fn compute_graph_digest(
    id: &str,
    name: &str,
    nodes: &[GraphNode],
    edges: &[GraphEdge],
) -> String {
    let payload = serde_json::json!({
        "id": id,
        "name": name,
        "nodes": nodes,
        "edges": edges,
    });
    let mut hasher = Sha256::new();
    hasher.update(payload.to_string().as_bytes());
    format!("{:x}", hasher.finalize())
}

pub fn evaluate_edge_condition(
    edge: &GraphEdge,
    node_ok: bool,
    gate_passed: Option<bool>,
    output: Option<&str>,
    edge_retry_count: usize,
) -> bool {
    match edge.condition {
        EdgeCondition::Always => node_ok,
        EdgeCondition::GatePassed => node_ok && gate_passed == Some(true),
        EdgeCondition::OutputContains => {
            if !node_ok {
                return false;
            }
            match edge.match_pattern.as_deref() {
                Some(pat) if !pat.trim().is_empty() => {
                    let hay = output.unwrap_or("").to_ascii_lowercase();
                    hay.contains(&pat.trim().to_ascii_lowercase())
                }
                _ => true,
            }
        }
        EdgeCondition::OnFailureRetry => {
            let failed = !node_ok || gate_passed == Some(false);
            failed && edge_retry_count < edge.max_iterations
        }
    }
}

fn estimate_node_ms(node: &GraphNode) -> u64 {
    match node.kind {
        GraphNodeKind::Agent => {
            let len = node.prompt.as_deref().map(|p| p.len()).unwrap_or(80) as u64;
            (1800 + len * 12).clamp(1800, 12000)
        }
        GraphNodeKind::Gate => 1200,
        GraphNodeKind::HumanCheckpoint => 500,
        GraphNodeKind::NestedGraph => 4500,
    }
}

/// Computes levelized execution waves and two-pass Critical Path Method (CPM) slack analysis.
pub fn critical_path_analysis(graph: &GraphSpec) -> CriticalPathSummary {
    let mut forward = DiGraph::<String, ()>::new();
    let mut idx_map: HashMap<String, NodeIndex> = HashMap::new();
    let mut node_map: HashMap<String, &GraphNode> = HashMap::new();
    for n in &graph.nodes {
        let idx = forward.add_node(n.id.clone());
        idx_map.insert(n.id.clone(), idx);
        node_map.insert(n.id.clone(), n);
    }

    let mut preds: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut succs: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for e in &graph.edges {
        if matches!(e.condition, EdgeCondition::OnFailureRetry) {
            continue;
        }
        if let (Some(&u), Some(&v)) = (idx_map.get(&e.from), idx_map.get(&e.to)) {
            forward.add_edge(u, v, ());
            preds.entry(e.to.clone()).or_default().push(e.from.clone());
            succs.entry(e.from.clone()).or_default().push(e.to.clone());
        }
    }

    let order: Vec<String> = match toposort(&forward, None) {
        Ok(indices) => indices.into_iter().map(|i| forward[i].clone()).collect(),
        Err(_) => graph.nodes.iter().map(|n| n.id.clone()).collect(),
    };

    // Wave levels (level 0 = roots)
    let mut wave_level: BTreeMap<String, usize> = BTreeMap::new();
    for id in &order {
        let lvl = preds
            .get(id)
            .map(|ps| {
                ps.iter()
                    .filter_map(|p| wave_level.get(p))
                    .map(|l| l + 1)
                    .max()
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        wave_level.insert(id.clone(), lvl);
    }
    let max_lvl = wave_level.values().copied().max().unwrap_or(0);
    let mut waves: Vec<Vec<String>> = vec![Vec::new(); max_lvl + 1];
    for id in &order {
        let lvl = wave_level.get(id).copied().unwrap_or(0);
        waves[lvl].push(id.clone());
    }

    // Forward pass: ES / EF
    let mut es: BTreeMap<String, u64> = BTreeMap::new();
    let mut ef: BTreeMap<String, u64> = BTreeMap::new();
    let mut est: BTreeMap<String, u64> = BTreeMap::new();
    for id in &order {
        let dur = node_map.get(id).map(|n| estimate_node_ms(n)).unwrap_or(1000);
        let earliest_start = preds
            .get(id)
            .map(|ps| ps.iter().filter_map(|p| ef.get(p).copied()).max().unwrap_or(0))
            .unwrap_or(0);
        es.insert(id.clone(), earliest_start);
        ef.insert(id.clone(), earliest_start + dur);
        est.insert(id.clone(), dur);
    }

    let total_est_ms = ef.values().copied().max().unwrap_or(0);

    // Backward pass: LS / LF
    let mut ls: BTreeMap<String, u64> = BTreeMap::new();
    let mut lf: BTreeMap<String, u64> = BTreeMap::new();
    for id in order.iter().rev() {
        let dur = est.get(id).copied().unwrap_or(1000);
        let latest_finish = succs
            .get(id)
            .and_then(|ss| ss.iter().filter_map(|s| ls.get(s).copied()).min())
            .unwrap_or(total_est_ms);
        lf.insert(id.clone(), latest_finish);
        ls.insert(id.clone(), latest_finish.saturating_sub(dur));
    }

    let mut critical_node_ids = Vec::new();
    let mut node_metrics = Vec::with_capacity(order.len());
    for id in &order {
        let est_ms = est.get(id).copied().unwrap_or(1000);
        let earliest_start_ms = es.get(id).copied().unwrap_or(0);
        let earliest_finish_ms = ef.get(id).copied().unwrap_or(est_ms);
        let latest_start_ms = ls.get(id).copied().unwrap_or(0);
        let slack_ms = latest_start_ms.saturating_sub(earliest_start_ms);
        let on_critical_path = slack_ms == 0;
        if on_critical_path {
            critical_node_ids.push(id.clone());
        }
        let label = node_map
            .get(id)
            .map(|n| n.label.clone())
            .unwrap_or_else(|| id.clone());
        node_metrics.push(CriticalPathNodeMetric {
            node_id: id.clone(),
            label,
            est_ms,
            earliest_start_ms,
            earliest_finish_ms,
            latest_start_ms,
            slack_ms,
            on_critical_path,
        });
    }

    CriticalPathSummary {
        graph_id: graph.id.clone(),
        total_est_ms,
        makespan_weight: total_est_ms,
        wave_count: waves.len(),
        critical_node_ids,
        waves,
        nodes: node_metrics,
    }
}

pub fn export_mermaid(graph: &GraphSpec) -> String {
    let cp = critical_path_analysis(graph);
    let crit_set: BTreeSet<&str> = cp.critical_node_ids.iter().map(|s| s.as_str()).collect();
    let mut out = String::from("flowchart LR\n");
    for n in &graph.nodes {
        let safe_label = n.label.replace('"', "'");
        let mode_badge = n
            .cognitive_mode
            .map(|m| format!(" [{}]", m.as_str()))
            .unwrap_or_default();
        let node_decl = match n.kind {
            GraphNodeKind::Agent => format!("  {}[\"{}{}\"]", n.id, safe_label, mode_badge),
            GraphNodeKind::Gate => format!("  {}{{\"{}\"}}", n.id, safe_label),
            GraphNodeKind::HumanCheckpoint => format!("  {}((\"{}\"))", n.id, safe_label),
            GraphNodeKind::NestedGraph => format!("  {}[[\"{}\"]]", n.id, safe_label),
        };
        out.push_str(&node_decl);
        out.push('\n');
        if crit_set.contains(n.id.as_str()) {
            out.push_str(&format!(
                "  style {} stroke:#e03131,stroke-width:2px\n",
                n.id
            ));
        }
    }
    for e in &graph.edges {
        let label = match e.condition {
            EdgeCondition::Always => "always".to_string(),
            EdgeCondition::GatePassed => "gate_passed".to_string(),
            EdgeCondition::OutputContains => format!(
                "contains: {}",
                e.match_pattern.as_deref().unwrap_or("*")
            ),
            EdgeCondition::OnFailureRetry => format!("retry <= {}", e.max_iterations),
        };
        if matches!(e.condition, EdgeCondition::OnFailureRetry) {
            out.push_str(&format!("  {} -.->|{}| {}\n", e.from, label, e.to));
        } else {
            out.push_str(&format!("  {} -->|{}| {}\n", e.from, label, e.to));
        }
    }
    out
}

pub fn export_dot(graph: &GraphSpec) -> String {
    let cp = critical_path_analysis(graph);
    let crit_set: BTreeSet<&str> = cp.critical_node_ids.iter().map(|s| s.as_str()).collect();
    let mut out = format!("digraph \"{}\" {{\n  rankdir=LR;\n", graph.id);
    for n in &graph.nodes {
        let safe_label = n.label.replace('"', "\\\"");
        let shape = match n.kind {
            GraphNodeKind::Agent => "box",
            GraphNodeKind::Gate => "diamond",
            GraphNodeKind::HumanCheckpoint => "doublecircle",
            GraphNodeKind::NestedGraph => "component",
        };
        let color = if crit_set.contains(n.id.as_str()) {
            ",color=\"#e03131\",penwidth=2"
        } else {
            ""
        };
        out.push_str(&format!(
            "  \"{}\" [label=\"{}\",shape={}{}];\n",
            n.id, safe_label, shape, color
        ));
    }
    for e in &graph.edges {
        let style = if matches!(e.condition, EdgeCondition::OnFailureRetry) {
            ",style=dashed"
        } else {
            ""
        };
        let lbl = match e.condition {
            EdgeCondition::Always => "always".to_string(),
            EdgeCondition::GatePassed => "gate_passed".to_string(),
            EdgeCondition::OutputContains => e
                .match_pattern
                .clone()
                .unwrap_or_else(|| "contains".into()),
            EdgeCondition::OnFailureRetry => format!("retry({})", e.max_iterations),
        };
        out.push_str(&format!(
            "  \"{}\" -> \"{}\" [label=\"{}\"{}];\n",
            e.from, e.to, lbl, style
        ));
    }
    out.push_str("}\n");
    out
}

pub fn default_preset_graphs() -> Vec<GraphSpec> {
    let spec_pr = GraphBuilder::new(
        "Spec-to-PR Gate Loop",
        "Plans implementation, executes build/test gate, pauses for human checkpoint before final PR synthesis",
    )
    .with_id("graph-spec-pr-loop")
    .with_max_global_iterations(8)
    .add_node(GraphNode {
        id: "plan".into(),
        label: "Architecture Plan".into(),
        kind: GraphNodeKind::Agent,
        prompt: Some("Design minimal implementation plan with explicit file boundaries and test coverage".into()),
        worker_id: None,
        gate_cmd: None,
        nested_graph_id: None,
        sandbox_tier: Some("seatbelt".into()),
        x: 60.0,
        y: 80.0,
        path_globs: vec!["PLAN.md".into()],
        cognitive_mode: Some(CognitiveMode::Plan),
    })
    .add_node(GraphNode {
        id: "implement".into(),
        label: "Implement Patch".into(),
        kind: GraphNodeKind::Agent,
        prompt: Some("Implement planned changes strictly inside workspace scope".into()),
        worker_id: None,
        gate_cmd: None,
        nested_graph_id: None,
        sandbox_tier: Some("seatbelt".into()),
        x: 280.0,
        y: 80.0,
        path_globs: vec!["src/**".into(), "core/**".into()],
        cognitive_mode: Some(CognitiveMode::Execute),
    })
    .add_node(GraphNode {
        id: "verify_gate".into(),
        label: "Test & Build Gate".into(),
        kind: GraphNodeKind::Gate,
        prompt: None,
        worker_id: None,
        gate_cmd: Some("test".into()),
        nested_graph_id: None,
        sandbox_tier: Some("seatbelt".into()),
        x: 500.0,
        y: 80.0,
        path_globs: Vec::new(),
        cognitive_mode: Some(CognitiveMode::Verify),
    })
    .add_node(GraphNode {
        id: "human_signoff".into(),
        label: "Owner Review Gate".into(),
        kind: GraphNodeKind::HumanCheckpoint,
        prompt: Some("Approve diff & test gate results before merging or running release push".into()),
        worker_id: None,
        gate_cmd: None,
        nested_graph_id: None,
        sandbox_tier: None,
        x: 720.0,
        y: 80.0,
        path_globs: Vec::new(),
        cognitive_mode: Some(CognitiveMode::Decide),
    })
    .add_edge(GraphEdge {
        from: "plan".into(),
        to: "implement".into(),
        condition: EdgeCondition::Always,
        match_pattern: None,
        max_iterations: 1,
    })
    .add_edge(GraphEdge {
        from: "implement".into(),
        to: "verify_gate".into(),
        condition: EdgeCondition::Always,
        match_pattern: None,
        max_iterations: 1,
    })
    .add_edge(GraphEdge {
        from: "verify_gate".into(),
        to: "implement".into(),
        condition: EdgeCondition::OnFailureRetry,
        match_pattern: None,
        max_iterations: 2,
    })
    .add_edge(GraphEdge {
        from: "verify_gate".into(),
        to: "human_signoff".into(),
        condition: EdgeCondition::GatePassed,
        match_pattern: None,
        max_iterations: 1,
    })
    .build();

    let sec_audit = GraphBuilder::new(
        "Security Audit & Hardening",
        "Audits secrets and sandbox rules, gates with gitleaks check, summarizes findings",
    )
    .with_id("graph-security-audit")
    .with_max_global_iterations(6)
    .add_node(GraphNode {
        id: "audit".into(),
        label: "Security Audit".into(),
        kind: GraphNodeKind::Agent,
        prompt: Some("Audit auth headers, sandbox rules, and key isolation across modules".into()),
        worker_id: None,
        gate_cmd: None,
        nested_graph_id: None,
        sandbox_tier: Some("docker".into()),
        x: 80.0,
        y: 80.0,
        path_globs: vec!["core/**".into()],
        cognitive_mode: Some(CognitiveMode::Gather),
    })
    .add_node(GraphNode {
        id: "gitleaks_gate".into(),
        label: "Gitleaks Secret Scan".into(),
        kind: GraphNodeKind::Gate,
        prompt: None,
        worker_id: None,
        gate_cmd: Some("gitleaks".into()),
        nested_graph_id: None,
        sandbox_tier: Some("seatbelt".into()),
        x: 340.0,
        y: 80.0,
        path_globs: Vec::new(),
        cognitive_mode: Some(CognitiveMode::Verify),
    })
    .add_node(GraphNode {
        id: "brief".into(),
        label: "Remediation Brief".into(),
        kind: GraphNodeKind::Agent,
        prompt: Some("Produce concise remediation summary from verified audit findings".into()),
        worker_id: None,
        gate_cmd: None,
        nested_graph_id: None,
        sandbox_tier: Some("seatbelt".into()),
        x: 600.0,
        y: 80.0,
        path_globs: Vec::new(),
        cognitive_mode: Some(CognitiveMode::Monitor),
    })
    .add_edge(GraphEdge {
        from: "audit".into(),
        to: "gitleaks_gate".into(),
        condition: EdgeCondition::Always,
        match_pattern: None,
        max_iterations: 1,
    })
    .add_edge(GraphEdge {
        from: "gitleaks_gate".into(),
        to: "brief".into(),
        condition: EdgeCondition::GatePassed,
        match_pattern: None,
        max_iterations: 1,
    })
    .build();

    [spec_pr, sec_audit].into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builder_rejects_unbounded_cycle_and_allows_retry_cycle() {
        let unbounded = GraphBuilder::new("bad", "bad cycle")
            .add_node(GraphNode {
                id: "a".into(),
                label: "A".into(),
                kind: GraphNodeKind::Agent,
                prompt: Some("step a".into()),
                worker_id: None,
                gate_cmd: None,
                nested_graph_id: None,
                sandbox_tier: None,
                x: 0.0,
                y: 0.0,
                path_globs: Vec::new(),
                cognitive_mode: None,
            })
            .add_node(GraphNode {
                id: "b".into(),
                label: "B".into(),
                kind: GraphNodeKind::Gate,
                prompt: None,
                worker_id: None,
                gate_cmd: Some("test".into()),
                nested_graph_id: None,
                sandbox_tier: None,
                x: 100.0,
                y: 0.0,
                path_globs: Vec::new(),
                cognitive_mode: None,
            })
            .add_edge(GraphEdge {
                from: "a".into(),
                to: "b".into(),
                condition: EdgeCondition::Always,
                match_pattern: None,
                max_iterations: 1,
            })
            .add_edge(GraphEdge {
                from: "b".into(),
                to: "a".into(),
                condition: EdgeCondition::Always,
                match_pattern: None,
                max_iterations: 1,
            })
            .build();
        assert!(unbounded.is_err());

        let presets = default_preset_graphs();
        assert_eq!(presets.len(), 2);
        assert_eq!(presets[0].sha256_digest.len(), 64);

        let cp = critical_path_analysis(&presets[0]);
        assert!(cp.total_est_ms > 0);
        assert!(!cp.critical_node_ids.is_empty());
        assert_eq!(cp.wave_count, 4);

        let mmd = export_mermaid(&presets[0]);
        assert!(mmd.contains("flowchart LR"));
        assert!(mmd.contains("verify_gate -.->|retry <= 2| implement"));

        let dot = export_dot(&presets[0]);
        assert!(dot.contains("digraph \"graph-spec-pr-loop\""));
    }
}
