use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum KeyCostTier {
    Local,
    #[default]
    FreeTier,
    MeteredPaid,
}

impl KeyCostTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            KeyCostTier::Local => "local",
            KeyCostTier::FreeTier => "free_tier",
            KeyCostTier::MeteredPaid => "metered_paid",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "local" | "local_free" => KeyCostTier::Local,
            "metered" | "paid" | "metered_paid" => KeyCostTier::MeteredPaid,
            _ => KeyCostTier::FreeTier,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Provider {
    pub id: String,
    pub base_url: String,
    pub style: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Agent {
    pub id: String,
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Queued,
    Leased,
    Running,
    Done,
    Unverified,
    Killed,
    Failed,
    Blocked,
    Escalated,
}

impl RunState {
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Queued | Self::Leased | Self::Running)
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            RunState::Queued => "queued",
            RunState::Leased => "leased",
            RunState::Running => "running",
            RunState::Done => "done",
            RunState::Unverified => "unverified",
            RunState::Killed => "killed",
            RunState::Failed => "failed",
            RunState::Blocked => "blocked",
            RunState::Escalated => "escalated",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "queued" => RunState::Queued,
            "leased" => RunState::Leased,
            "running" => RunState::Running,
            "done" => RunState::Done,
            "unverified" => RunState::Unverified,
            "killed" => RunState::Killed,
            "blocked" => RunState::Blocked,
            "escalated" => RunState::Escalated,
            _ => RunState::Failed,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionStep {
    pub ts: f64,
    pub stage: String,
    pub title: String,
    pub detail: String,
    pub tone: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CookedPromptInfo {
    pub raw_prompt: String,
    pub cooked_prompt: String,
    pub task_class: String,
    pub selected_skill: String,
    pub selected_command: String,
    pub selected_hook: String,
    pub retrieval_sources: Vec<String>,
    pub gate_policy: String,
    #[serde(default)]
    pub workflow_loop: Option<String>,
    #[serde(default)]
    pub skills: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Run {
    pub id: String,
    pub created_at: String,
    pub worker: String,
    pub caller: Option<String>,
    pub key_name: Option<String>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub prompt: String,
    pub gate: Option<String>,
    pub state: RunState,
    pub pid: Option<u32>,
    #[serde(default)]
    pub os_pid: Option<u32>,
    pub elapsed_ms: Option<u64>,
    pub gate_passed: Option<bool>,
    #[serde(default)]
    pub gate_status: Option<String>,
    #[serde(default)]
    pub worktree_path: Option<String>,
    #[serde(default)]
    pub cost_tier: Option<String>,
    #[serde(default)]
    pub budget_approved: Option<bool>,
    pub error: Option<String>,
    pub output: Option<String>,
    pub task_class: Option<String>,
    pub receipt_id: Option<String>,
    pub parent_run_id: Option<String>,
    pub cooked: Option<CookedPromptInfo>,
    pub steps: Vec<SessionStep>,
    pub fanout_group: Option<String>,
    pub failover_from: Option<String>,
    #[serde(default)]
    pub escalation_from: Option<String>,
    #[serde(default)]
    pub sandbox_tier: Option<String>,
    /// Where: host machine where the run executed.
    #[serde(default)]
    pub host: Option<String>,
    /// Where: target path/repo where the run executed.
    #[serde(default)]
    pub target: Option<String>,
    /// Artifacts: output files produced by the run.
    #[serde(default)]
    pub artifact_files: Vec<String>,
    #[serde(default)]
    pub complexity_tier: Option<String>,
    #[serde(default)]
    pub spec_id: Option<String>,
    pub tokens_in: Option<u64>,
    pub tokens_out: Option<u64>,
    #[serde(default)]
    pub cognitive_mode: Option<CognitiveMode>,
    #[serde(default)]
    pub recall_hits: Vec<String>,
    #[serde(default)]
    pub patch_proposal_ids: Vec<String>,
    #[serde(default)]
    pub stall_count: u32,
    #[serde(default)]
    pub failure_class: Option<String>,
    #[serde(default)]
    pub log_path: Option<String>,
    #[serde(default)]
    pub pgid: Option<u32>,
    #[serde(default)]
    pub last_activity_at: Option<String>,
    /// Hard wall-clock execution budget, including verification.
    #[serde(default)]
    pub execution_timeout_s: Option<u64>,
    #[serde(default)]
    pub worktree_status: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Overview {
    pub running: usize,
    pub live_workers: usize,
    pub completed_24h: usize,
    pub failed_24h: usize,
    pub avg_duration_s: Option<f64>,
    pub cost_24h_usd: Option<f64>,
    pub calls_24h: Option<usize>,
    pub cpu_pct: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerStatus {
    pub name: String,
    pub status: String,
    pub calls_24h: usize,
    pub ok_24h: usize,
    pub key: Option<String>,
    pub provider: Option<String>,
    pub cooling_remaining_s: u64,
    pub rpm_limit: usize,
    pub inflight: usize,
    #[serde(default)]
    pub cost_tier: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub fail_count: usize,
    #[serde(default)]
    pub last_used_at: Option<f64>,
    #[serde(default)]
    pub observed_rpm_limit: Option<usize>,
    #[serde(default)]
    pub observed_rpm_remaining: Option<usize>,
    #[serde(default)]
    pub success_rate_24h: Option<f64>,
    #[serde(default)]
    pub top_error_24h: Option<String>,
    #[serde(default)]
    pub configured_model: Option<String>,
    #[serde(default)]
    pub healthy: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveWorker {
    pub pid: u32,
    pub worker: String,
    pub caller: Option<String>,
    pub key: Option<String>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub run_id: Option<String>,
    pub task: String,
    pub started: f64,
    pub elapsed_s: f64,
    pub fanout_group: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionRow {
    #[serde(default)]
    pub provider: Option<String>,
    pub id: String,
    pub ts: f64,
    pub prompt: String,
    pub worker: String,
    pub caller: Option<String>,
    pub key: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    pub state: String,
    pub duration_s: f64,
    pub reason: Option<String>,
    pub output: Option<String>,
    pub receipt_id: Option<String>,
    pub cooked: Option<CookedPromptInfo>,
    pub steps: Vec<SessionStep>,
    pub fanout_group: Option<String>,
    pub failover_from: Option<String>,
    pub tokens_in: Option<u64>,
    pub tokens_out: Option<u64>,
    #[serde(default)]
    pub gate_status: Option<String>,
    #[serde(default)]
    pub cost_tier: Option<String>,
    #[serde(default)]
    pub escalation_from: Option<String>,
    #[serde(default)]
    pub sandbox_tier: Option<String>,
    #[serde(default)]
    pub complexity_tier: Option<String>,
    #[serde(default)]
    pub spec_id: Option<String>,
    #[serde(default)]
    pub cognitive_mode: Option<CognitiveMode>,
    #[serde(default)]
    pub recall_hits: Vec<String>,
    #[serde(default)]
    pub stall_count: u32,
    #[serde(default)]
    pub failure_class: Option<String>,
    #[serde(default)]
    pub log_path: Option<String>,
    #[serde(default)]
    pub worktree_path: Option<String>,
    #[serde(default)]
    pub worktree_status: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobRow {
    pub name: String,
    pub source: String,
    #[serde(default = "default_job_scope")]
    pub scope: String,
    #[serde(default)]
    pub read_only: bool,
    pub schedule: String,
    pub command: String,
    pub every_s: Option<u64>,
    pub last: Option<f64>,
    pub rc: Option<i32>,
    pub paused: Option<bool>,
    pub next_in_s: Option<u64>,
    pub prompt: Option<String>,
    pub health: String,
    pub running_pid: Option<u32>,
    pub crash_count: u32,
    pub restart_count: u32,
    pub auto_restart: bool,
    pub last_error: Option<String>,
    pub log_tail: Vec<String>,
}

fn default_job_scope() -> String {
    "managed".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveCronProcess {
    pub pid: u32,
    pub job_name: String,
    pub source: String,
    pub command: String,
    pub cpu_pct: f64,
    pub mem_mb: f64,
    pub elapsed_s: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouterState {
    pub up: bool,
    pub serve: bool,
    pub proxy: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemInfo {
    pub cpu_pct: Option<f64>,
    pub load1: Option<f64>,
    pub ram_used_gb: Option<f64>,
    pub ram_total_gb: Option<f64>,
    pub disk_used_gb: Option<f64>,
    pub disk_total_gb: Option<f64>,
    #[serde(default)]
    pub app_cpu_pct: Option<f64>,
    #[serde(default)]
    pub app_ram_gb: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelemetryPoint {
    pub ts: f64,
    pub cpu_pct: f64,
    pub ram_pct: f64,
    pub disk_pct: f64,
    pub active_runs: usize,
    pub rpm: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ReadinessReport {
    pub pi_installed: bool,
    pub pi_path: Option<String>,
    pub mini_harness_ready: bool,
    pub agents_count: usize,
    pub free_keys_count: usize,
    pub paid_keys_count: usize,
    pub external_skills_count: usize,
    pub mode: String,
    pub recommendations: Vec<String>,
    #[serde(default)]
    pub daemon_ok: bool,
    #[serde(default)]
    pub dispatch_ready: bool,
    #[serde(default)]
    pub indexed_cold_skills_count: usize,
    #[serde(default)]
    pub prompt_templates_count: usize,
    #[serde(default)]
    pub trusted_workspaces_count: usize,
    #[serde(default)]
    pub mcp_configured_agents: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OvernightTicket {
    pub id: String,
    pub title: String,
    pub prompt: String,
    pub repo_path: Option<String>,
    pub status: String,
    pub cost_tier: String,
    pub estimated_tokens: u64,
    pub created_at: String,
    pub run_id: Option<String>,
    pub gate_status: Option<String>,
    pub summary: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct OvernightSummary {
    pub enabled: bool,
    pub free_only: bool,
    pub nightly_budget_usd: f64,
    pub spent_today_usd: f64,
    pub runs_tonight: usize,
    pub max_runs_per_night: usize,
    pub tickets: Vec<OvernightTicket>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelectionEventRow {
    pub ts: f64,
    pub event_kind: String, // "suggested" | "read"
    #[serde(default)]
    pub skill_name: Option<String>,
    #[serde(default)]
    pub skill_id: Option<String>,
    #[serde(default)]
    pub query_preview: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SelectionSummary {
    pub skills: usize,
    pub commands: usize,
    pub hooks: usize,
    pub loops: usize,
    pub agents: usize,
    pub prompts: usize,
    pub suggested_total: usize,
    pub read_total: usize,
    #[serde(default)]
    pub recent_events: Vec<SelectionEventRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub ts: f64,
    pub overview: Overview,
    pub workers: Vec<WorkerStatus>,
    pub workers_live: Vec<LiveWorker>,
    pub sessions: Vec<SessionRow>,
    pub jobs: Vec<JobRow>,
    pub cron_live: Vec<LiveCronProcess>,
    pub router: RouterState,
    pub system: SystemInfo,
    pub telemetry: Vec<TelemetryPoint>,
    #[serde(default)]
    pub readiness: ReadinessReport,
    #[serde(default)]
    pub overnight: OvernightSummary,
    #[serde(default)]
    pub watchdog: Option<crate::watchdog::WatchdogStatus>,
    #[serde(default)]
    pub sandbox: Option<crate::sandbox::SandboxHealth>,
    #[serde(default)]
    pub swarm: Option<crate::swarm::SwarmSummary>,
    #[serde(default)]
    pub gateway: Option<crate::channels::GatewayMemorySummary>,
    #[serde(default)]
    pub specs: Vec<crate::spec_engine::KiroSpecManifest>,
    #[serde(default)]
    pub graphs: Vec<GraphSpec>,
    #[serde(default)]
    pub graph_executions: Vec<GraphExecutionState>,
    #[serde(default)]
    pub dispatch_events: Vec<DispatchEvent>,
    #[serde(default)]
    pub trusted_workspaces: Vec<TrustedWorkspace>,
    #[serde(default)]
    pub indexed_skills_count: usize,
    #[serde(default)]
    pub prompt_templates_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection_summary: Option<SelectionSummary>,
    #[serde(default)]
    pub hermes: Option<HermesLearningSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DispatchEvent {
    pub event_id: String,
    pub ts: f64,
    pub caller: String,
    pub router: String,
    pub worker: String,
    #[serde(default)]
    pub key_name: Option<String>,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub graph_id: Option<String>,
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub node_id: Option<String>,
    pub status: String,
    #[serde(default)]
    pub sandbox_tier: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyRpmMetric {
    pub key_name: String,
    pub provider: String,
    pub rpm_limit: usize,
    pub rpm_used: usize,
    pub headroom: usize,
    pub inflight: usize,
    pub cooling_remaining_s: u64,
    pub last_used_at: f64,
    #[serde(default)]
    pub observed_rpm_limit: Option<usize>,
    #[serde(default)]
    pub observed_rpm_remaining: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpmCheckResult {
    pub allowed: bool,
    pub provider: String,
    pub rpm_limit: usize,
    pub rpm_used: usize,
    pub headroom: usize,
    pub cooling_keys: usize,
    #[serde(default)]
    pub recommended_key: Option<String>,
    pub recommended_wait_s: u64,
    pub keys: Vec<KeyRpmMetric>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphNodeKind {
    Agent,
    Gate,
    HumanCheckpoint,
    NestedGraph,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphNode {
    pub id: String,
    pub label: String,
    pub kind: GraphNodeKind,
    #[serde(default)]
    pub prompt: Option<String>,
    #[serde(default)]
    pub worker_id: Option<String>,
    #[serde(default)]
    pub gate_cmd: Option<String>,
    #[serde(default)]
    pub nested_graph_id: Option<String>,
    #[serde(default)]
    pub sandbox_tier: Option<String>,
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub path_globs: Vec<String>,
    #[serde(default)]
    pub cognitive_mode: Option<CognitiveMode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeCondition {
    Always,
    GatePassed,
    OutputContains,
    OnFailureRetry,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphEdge {
    pub from: String,
    pub to: String,
    pub condition: EdgeCondition,
    #[serde(default)]
    pub match_pattern: Option<String>,
    #[serde(default = "default_edge_max_iters")]
    pub max_iterations: usize,
}

fn default_edge_max_iters() -> usize {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphSpec {
    pub id: String,
    pub name: String,
    pub description: String,
    pub created_at: String,
    pub sha256_digest: String,
    #[serde(default = "default_graph_max_iters")]
    pub max_global_iterations: usize,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

fn default_graph_max_iters() -> usize {
    12
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphExecutionStatus {
    Pending,
    Running,
    WaitingHuman,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HumanCheckpointPrompt {
    pub node_id: String,
    pub label: String,
    pub message: String,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphNodeResult {
    pub node_id: String,
    pub status: String,
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub output: Option<String>,
    #[serde(default)]
    pub gate_passed: Option<bool>,
    #[serde(default)]
    pub attempts: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphExecutionState {
    pub execution_id: String,
    pub graph_id: String,
    pub graph_name: String,
    pub status: GraphExecutionStatus,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub current_wave: usize,
    #[serde(default)]
    pub active_node_ids: Vec<String>,
    #[serde(default)]
    pub completed_node_ids: Vec<String>,
    #[serde(default)]
    pub node_results: BTreeMap<String, GraphNodeResult>,
    #[serde(default)]
    pub edge_retry_counts: BTreeMap<String, usize>,
    #[serde(default)]
    pub waiting_checkpoint: Option<HumanCheckpointPrompt>,
    #[serde(default)]
    pub error: Option<String>,
}

/// Who: identity of the actor and execution context for a routed/dispatched run.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ReceiptIdentity {
    pub worker: String,
    pub worker_agent: Option<String>,
    pub key_name: Option<String>,
    pub key_tier: Option<String>,
    pub caller: Option<String>,
    pub caller_role: Option<String>,
    pub pid: Option<u32>,
    pub os_pid: Option<u32>,
}

/// What: content and capability traceability for a routed/dispatched run.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ReceiptContent {
    /// Raw (secret-redacted) prompt text for full what-traceability.
    pub prompt: String,
    pub prompt_hash: String,
    pub task_class: Option<String>,
    pub capability_required: Option<String>,
    pub capabilities_offered: Vec<String>,
    pub missing_capabilities: Vec<String>,
    pub cooked_prompt_hash: Option<String>,
}

/// Where: environment and location traceability for a routed/dispatched run.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ReceiptLocation {
    pub worktree_path: Option<String>,
    pub host: Option<String>,
    pub target: Option<String>,
    pub sandbox_tier: Option<String>,
}

/// Why: routing decision and scoring traceability for a routed/dispatched run.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ReceiptDecision {
    pub routing_decision: String,
    pub selection_score: Option<f64>,
    pub policy_hash: String,
    pub alternatives_scores: Vec<ReceiptAlternativeScore>,
    pub exclusions_summary: Vec<ReceiptExclusionSummary>,
}

/// A scored alternative candidate from routing, with exclusion info if applicable.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReceiptAlternativeScore {
    pub worker: String,
    pub model: Option<String>,
    pub score: f64,
    pub reason: String,
    pub excluded: bool,
    pub exclusion_code: Option<String>,
}

/// Summary of an exclusion for receipt-level review.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReceiptExclusionSummary {
    pub candidate_id: String,
    pub code: String,
    pub evidence: String,
}

/// Dependencies: parent/child and group relationships for a routed/dispatched run.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ReceiptDependencies {
    pub parent_run_id: Option<String>,
    pub fanout_group: Option<String>,
    pub child_run_ids: Vec<String>,
    pub failover_from: Option<String>,
    pub escalation_from: Option<String>,
}

/// Artifacts: outputs and gate results for a routed/dispatched run.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ReceiptArtifacts {
    pub output_files: Vec<String>,
    pub gate_results: Vec<GateResultArtifact>,
    pub diff_summary: Option<String>,
    pub tokens_in: Option<u64>,
    pub tokens_out: Option<u64>,
}

/// A single gate result captured as a receipt artifact.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateResultArtifact {
    pub gate: String,
    pub status: String,
    pub passed: Option<bool>,
    pub detail: String,
    pub elapsed_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReceiptSelection {
    pub worker: String,
    pub model: Option<String>,
    pub capabilities: Vec<String>,
    pub missing_capabilities: Vec<String>,
    pub effort: Option<String>,
    pub gate: Option<String>,
    pub reason: String,
    pub capability_score: Option<f64>,
    pub total_score: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReceiptExclusion {
    pub candidate_id: String,
    pub code: String,
    pub evidence: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Receipt {
    pub receipt_id: String,
    pub context_hash: String,
    pub catalog_hash: String,
    pub policy_hash: String,
    pub pool_hash: String,
    pub registry_hash: String,
    pub phase: String,
    pub selected: Option<ReceiptSelection>,
    pub alternatives: Vec<ReceiptSelection>,
    pub exclusions: Vec<ReceiptExclusion>,
    pub abstention: Option<String>,
    pub created_at: String,
    pub caller: Option<String>,
    pub cooked: Option<CookedPromptInfo>,
    /// Who: identity traceability (worker, key, caller).
    #[serde(default)]
    pub who: ReceiptIdentity,
    /// What: content and capability traceability (prompt, task_class, capability).
    #[serde(default)]
    pub what: ReceiptContent,
    /// Where: environment and location traceability (worktree, host, target).
    #[serde(rename = "where")]
    #[serde(default)]
    pub location: ReceiptLocation,
    /// Why: routing decision and scoring traceability.
    #[serde(default)]
    pub why: ReceiptDecision,
    /// Dependencies: parent/child and group relationships.
    #[serde(default)]
    pub dependencies: ReceiptDependencies,
    /// Artifacts: outputs and gate results.
    #[serde(default)]
    pub artifacts: ReceiptArtifacts,
    #[serde(default)]
    pub cognitive_mode: Option<CognitiveMode>,
    #[serde(default)]
    pub steering_rules: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredWorker {
    pub id: String,
    pub agent: String,
    pub key_name: Option<String>,
    pub provider: String,
    pub base_url: Option<String>,
    pub model: Option<String>,
    pub write_access: bool,
    pub path: Option<String>,
    #[serde(default)]
    pub cost_tier: KeyCostTier,
    /// True when this worker is backed by a remote Oracle VM router reached via SSH tunnel.
    #[serde(default)]
    pub is_remote: bool,
    /// SSH host used to reach the remote router (only for remote workers).
    #[serde(default)]
    pub ssh_host: Option<String>,
    /// Local port forwarding to the remote router's loopback API (only for remote workers).
    #[serde(default)]
    pub tunnel_port: Option<u16>,
    /// Capabilities this worker can satisfy (e.g. `vision`, `reasoning`, `code_generation`).
    #[serde(default)]
    pub capabilities: Vec<String>,
}

/// Registration of a remote Lingonberry Router (e.g. Oracle Cloud VM) as a worker pool.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteWorkerPool {
    pub id: String,
    pub name: String,
    pub ssh_host: String,
    #[serde(default = "default_ssh_port")]
    pub ssh_port: u16,
    #[serde(default = "default_ssh_user")]
    pub ssh_user: String,
    pub ssh_key_path: Option<String>,
    /// Loopback base URL of the remote router, reached via the tunnel (e.g. http://127.0.0.1:8799).
    pub remote_base_url: String,
    /// Local port to forward to the remote router's API port.
    #[serde(default = "default_tunnel_port")]
    pub local_tunnel_port: u16,
    /// Capabilities advertised by the remote pool (used for capability-based routing).
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub cost_tier: KeyCostTier,
    /// Bearer token used to authenticate against the remote router's API.
    pub remote_api_token: String,
    #[serde(default)]
    pub enabled: bool,
}

fn default_ssh_port() -> u16 {
    22
}

fn default_ssh_user() -> String {
    "root".into()
}

fn default_tunnel_port() -> u16 {
    0 // 0 means "pick a free port at connect time"
}

/// Live state of an SSH tunnel to a remote worker pool.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TunnelState {
    pub pool_id: String,
    pub status: TunnelStatus,
    pub local_port: u16,
    pub pid: u32,
    #[serde(default)]
    pub connected_at: Option<f64>,
    #[serde(default)]
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TunnelStatus {
    Disconnected,
    Connecting,
    Connected,
    Failed,
}

/// Request forwarded to a remote router's `/api/run` over the SSH tunnel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteDispatchRequest {
    pub prompt: String,
    pub caller: Option<String>,
    pub phase: String,
    pub gate: Option<String>,
    pub read_only: bool,
}

/// Result of a remote dispatch, translated back into local run terminology.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteDispatchResult {
    pub run_id: String,
    pub output: Option<String>,
    pub error: Option<String>,
    pub state: String,
    pub elapsed_ms: Option<u64>,
}

/// Capability required to satisfy a cooked task class (for `what.capability_required`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapabilityRequirement {
    pub task_class: String,
    pub capability: String,
    pub alternatives: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveryData {
    pub agents: Vec<Agent>,
    pub keys: BTreeMap<String, Vec<String>>,
    pub providers: BTreeMap<String, Provider>,
    pub library_dirs: Vec<String>,
    pub ssh_hosts: Vec<String>,
    pub git_projects: Vec<String>,
    pub browsers: Vec<String>,
    #[serde(default)]
    pub stores: Vec<crate::stores::StoreKey>,
    #[serde(default)]
    pub keychain_slots: Vec<KeychainSlotMeta>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeychainSlotMeta {
    pub slot: String,
    pub provider: String,
    pub label: String,
    pub cost_tier: String,
    pub rpm_limit: Option<usize>,
    pub base_url: Option<String>,
    pub model: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelfConfigTarget {
    pub target: String,
    pub scope: String,
    pub path: String,
    pub status: String,
    pub reason: String,
    pub snippet: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelfConfigPlan {
    pub os: String,
    pub preferred_root: String,
    pub strategy: String,
    pub targets: Vec<SelfConfigTarget>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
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

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "reasoning" => Some(ModelCapability::Reasoning),
            "vision" => Some(ModelCapability::Vision),
            "coding" | "code_generation" => Some(ModelCapability::Coding),
            "fast" => Some(ModelCapability::Fast),
            "cheap" | "local" | "free" => Some(ModelCapability::Cheap),
            "orchestrator" | "planning" => Some(ModelCapability::Orchestrator),
            _ => None,
        }
    }
}

/// A single worker declaration loaded from capabilities.json.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub struct CapabilityWorkerDecl {
    pub id: Option<String>,
    pub agent: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    pub cost_tier: Option<String>,
    #[serde(default)]
    pub write_access: Option<bool>,
    #[serde(default)]
    pub override_: Option<bool>,
}

/// Per-task-class required + preferred capability policy from capabilities.json.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub struct TaskPolicyDecl {
    pub task_class: String,
    #[serde(default)]
    pub required: Vec<String>,
    #[serde(default)]
    pub preferred: Vec<String>,
}

/// Global cost-tier ceiling for routing eligibility.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub struct CostCeiling {
    pub max_tier: String,
}

/// Declarative capability catalog loaded from ~/.lingonberry/capabilities.json.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub struct CapabilitiesCatalog {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub workers: Vec<CapabilityWorkerDecl>,
    #[serde(default)]
    pub task_policy: Vec<TaskPolicyDecl>,
    #[serde(default)]
    pub cost_ceiling: Option<CostCeiling>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrustedWorkspace {
    pub path: String,
    pub project_hash: String,
    pub fnox_sha256: Option<String>,
    pub manifest_sha256: Option<String>,
    #[serde(default)]
    pub fnox_profiles: Vec<String>,
    pub trusted_at: String,
    pub last_verified_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceTrustStatus {
    pub path: String,
    pub project_hash: String,
    pub has_fnox_config: bool,
    pub has_local_env: bool,
    pub has_local_skills: bool,
    pub trusted: bool,
    pub status: String, // "trusted" | "untrusted" | "digest_changed" | "no_project_secrets"
    #[serde(default)]
    pub fnox_profiles: Vec<String>,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct EnvScope {
    pub cwd: Option<String>,
    pub project_hash: Option<String>,
    pub trusted: bool,
    pub fnox_config_path: Option<String>,
    #[serde(default)]
    pub fnox_profiles: Vec<String>,
    #[serde(default)]
    pub extra_env_files: Vec<String>,
    pub fnox_non_interactive: bool,
}

fn default_asset_kind() -> String {
    "skill".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SkillIndexEntry {
    pub id: String,
    #[serde(default = "default_asset_kind")]
    pub kind: String, // "skill" | "command" | "hook" | "loop" | "agent"
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub negative_triggers: Vec<String>,
    #[serde(default)]
    pub use_case: Option<String>,
    pub vault_path: String,
    pub skill_path: String,
    pub est_tokens: usize,
    pub sha256: String,
    pub source_kind: String, // "cold_vault" | "workspace" | "global" | "mini_harness"
    #[serde(default)]
    pub invocation: Option<String>,
    #[serde(default)]
    pub gate: Option<String>,
    #[serde(default)]
    pub score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillDocument {
    pub entry: SkillIndexEntry,
    pub body: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BriefHit {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub one_line: String,
    pub path: String,
    pub why: String,
    pub score: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invocation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BriefFailureHint {
    pub run_id: String,
    pub worker: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BriefResponse {
    pub task: String,
    pub hits: Vec<BriefHit>,
    pub abstained: bool,
    pub reranked: bool,
    /// Why `smart_select` was on but word search answered instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub past_failures: Vec<BriefFailureHint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptVariable {
    pub name: String,
    pub description: String,
    pub required: bool,
    #[serde(default)]
    pub default_value: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptTemplate {
    pub id: String,
    pub title: String,
    pub category: String,
    pub description: String,
    pub task_class: String,
    #[serde(default)]
    pub required_capabilities: Vec<String>,
    pub recommended_gate: String,
    #[serde(default)]
    pub variables: Vec<PromptVariable>,
    pub template: String,
    pub source: String, // "builtin" | "user" | "workspace"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenderedPrompt {
    pub template_id: String,
    pub title: String,
    pub task_class: String,
    pub recommended_gate: String,
    #[serde(default)]
    pub required_capabilities: Vec<String>,
    pub rendered_prompt: String,
    pub missing_variables: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HygieneReport {
    pub ok: bool,
    pub ran_at: String,
    pub skipped_active_runs: bool,
    pub deleted_runs: usize,
    pub deleted_receipts: usize,
    pub deleted_tickets: usize,
    pub deleted_specs: usize,
    pub vacuumed: bool,
    pub worktrees_removed: usize,
    pub worktrees_skipped: usize,
    #[serde(default)]
    pub worktree_errors: Vec<String>,
    pub memory_hashes_tracked: usize,
    pub vector_index_status: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CognitiveMode {
    Gather,
    Plan,
    Decide,
    #[default]
    Execute,
    Verify,
    Monitor,
}

impl CognitiveMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            CognitiveMode::Gather => "gather",
            CognitiveMode::Plan => "plan",
            CognitiveMode::Decide => "decide",
            CognitiveMode::Execute => "execute",
            CognitiveMode::Verify => "verify",
            CognitiveMode::Monitor => "monitor",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "gather" => CognitiveMode::Gather,
            "plan" => CognitiveMode::Plan,
            "decide" => CognitiveMode::Decide,
            "verify" => CognitiveMode::Verify,
            "monitor" => CognitiveMode::Monitor,
            _ => CognitiveMode::Execute,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DevelopmentStageSignals {
    pub git_dirty_files: usize,
    pub recent_failures_on_targets: usize,
    pub has_active_spec: bool,
    pub complexity_tier: String,
    pub matched_paths: Vec<String>,
    pub rationale: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptChopStrategy {
    SingleShot,
    Structural,
    LlmDagPlanner,
}

impl PromptChopStrategy {
    pub fn as_str(&self) -> &'static str {
        match self {
            PromptChopStrategy::SingleShot => "single_shot",
            PromptChopStrategy::Structural => "structural",
            PromptChopStrategy::LlmDagPlanner => "llm_dag_planner",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChopEvalMetrics {
    pub strategy: String,
    pub prompts_evaluated: usize,
    pub overlap_count: usize,
    pub gate_pass_rate: f64,
    pub avg_makespan_ms: f64,
    pub total_tokens: u64,
    pub rpm_calls: usize,
    pub path_lease_overlap_rate: f64,
    pub valid_dag_rate: f64,
    pub auto_promoted_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChopEvalCaseResult {
    pub id: String,
    pub title: String,
    pub cognitive_mode: CognitiveMode,
    pub auto_promoted: bool,
    pub branch_count: usize,
    pub single_shot_ms: u64,
    pub structural_ms: u64,
    pub llm_planner_ms: u64,
    pub structural_overlap_count: usize,
    pub llm_overlap_count: usize,
    pub gate_passed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChopEvalReport {
    pub evaluated_at: String,
    pub live_api_used: bool,
    pub prompt_count: usize,
    pub recommended_default: String,
    #[serde(flatten)]
    pub strategies: BTreeMap<String, ChopEvalMetrics>,
    pub cases: Vec<ChopEvalCaseResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoutingPrior {
    pub key: String,
    pub cognitive_mode: String,
    pub task_class: String,
    pub worker: String,
    pub model: Option<String>,
    pub attempts: u64,
    pub successes: u64,
    pub stalls: u64,
    pub avg_elapsed_ms: f64,
    pub updated_at: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillPatchProposal {
    pub id: String,
    pub created_at: String,
    pub status: String, // "pending" | "applied" | "rejected"
    pub target_path: String,
    pub title: String,
    pub rationale: String,
    pub diff_text: String,
    pub trigger_signature: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HermesLearningSummary {
    pub enabled: bool,
    pub auto_apply_passed: bool,
    pub fts_indexed_runs: usize,
    pub priors_count: usize,
    pub pending_proposals: usize,
    pub applied_proposals: usize,
    pub stalled_runs_detected: usize,
    #[serde(default)]
    pub priors: Vec<RoutingPrior>,
    #[serde(default)]
    pub proposals: Vec<SkillPatchProposal>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CriticalPathNodeMetric {
    pub node_id: String,
    pub label: String,
    pub est_ms: u64,
    pub earliest_start_ms: u64,
    pub earliest_finish_ms: u64,
    pub latest_start_ms: u64,
    pub slack_ms: u64,
    pub on_critical_path: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CriticalPathSummary {
    pub graph_id: String,
    pub total_est_ms: u64,
    pub makespan_weight: u64,
    pub wave_count: usize,
    pub critical_node_ids: Vec<String>,
    pub waves: Vec<Vec<String>>,
    pub nodes: Vec<CriticalPathNodeMetric>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusHeartbeat {
    pub ts: f64,
    pub running: usize,
    pub live_workers: usize,
    pub completed_24h: usize,
    pub failed_24h: usize,
    pub waiting_checkpoints: usize,
    pub pending_tickets: usize,
    pub pending_proposals: usize,
    pub rpm_used_total: usize,
    pub ram_used_pct: f64,
    pub rss_mb: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlwaysLoadedFile {
    pub name: String,
    pub path: String,
    pub bytes: usize,
    pub est_tokens: usize,
    pub scope: String,
    pub bloated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillUsageStat {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub source_kind: String,
    pub skill_path: String,
    pub est_tokens: usize,
    pub bytes: usize,
    pub suggested_count: usize,
    pub read_count: usize,
    pub last_used_at: Option<f64>,
    pub days_since_use: Option<u64>,
    pub status: String, // "active" | "stale_unused" | "oversized" | "duplicate" | "cold_archive"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckFinding {
    pub kind: String,     // "stale_unused" | "oversized" | "duplicate_trigger" | "bloated_config"
    pub severity: String, // "warn" | "info"
    pub name: String,
    pub path: String,
    pub bytes: usize,
    pub est_tokens: usize,
    pub days_unused: Option<u64>,
    pub reason: String,
    pub suggested_action: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchivedSkillRecord {
    pub id: String,
    pub name: String,
    pub original_path: String,
    pub archive_path: String,
    pub archived_at: String,
    pub sha256: String,
    pub est_tokens: usize,
    pub bytes: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CheckSummary {
    pub always_loaded_bytes: usize,
    pub always_loaded_tokens: usize,
    pub active_skills_count: usize,
    pub cold_archive_count: usize,
    pub stale_count: usize,
    pub oversized_count: usize,
    pub duplicate_count: usize,
    pub reclaimable_bytes: usize,
    pub reclaimable_tokens: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckReport {
    pub scanned_path: String,
    pub generated_at: String,
    pub summary: CheckSummary,
    #[serde(default)]
    pub always_loaded_files: Vec<AlwaysLoadedFile>,
    #[serde(default)]
    pub findings: Vec<CheckFinding>,
    #[serde(default)]
    pub skill_stats: Vec<SkillUsageStat>,
    #[serde(default)]
    pub archived: Vec<ArchivedSkillRecord>,
    #[serde(default)]
    pub suggested_commands: Vec<String>,
    pub brief: Option<BriefResponse>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveApplyResult {
    pub ok: bool,
    #[serde(default)]
    pub archived: Vec<ArchivedSkillRecord>,
    #[serde(default)]
    pub skipped: Vec<String>,
    pub report: CheckReport,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestoreSkillResult {
    pub ok: bool,
    pub restored: ArchivedSkillRecord,
    pub report: CheckReport,
}



