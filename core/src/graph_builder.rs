use crate::types::{
    EdgeCondition, GraphEdge, GraphNode, GraphNodeKind, GraphSpec,
};
use anyhow::{bail, Result};
use chrono::Utc;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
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

    // Verify all cycles are bounded retry cycles rather than accidental unbounded loops.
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
    hex::encode(hasher.finalize())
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
        assert!(presets[0].sha256_digest.len() == 64);
    }
}
