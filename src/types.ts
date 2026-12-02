export interface Provider {
  id: string;
  base_url: string;
  style: string | null;
}

export interface Agent {
  id: string;
  path: string | null;
}

export type RunState =
  | 'queued'
  | 'leased'
  | 'running'
  | 'done'
  | 'failed'
  | 'blocked'
  | 'escalated';

export type StepTone = 'info' | 'route' | 'active' | 'warn' | 'done';

export interface SessionStep {
  ts: number;
  stage:
    | 'received'
    | 'cooked'
    | 'routed'
    | 'leased'
    | 'dispatched'
    | 'failover'
    | 'escalated'
    | 'gate'
    | 'killed';
  title: string;
  detail: string;
  tone: StepTone;
}

export interface CookedPromptInfo {
  raw_prompt: string;
  cooked_prompt: string;
  task_class: string;
  selected_skill: string;
  selected_command: string;
  selected_hook: string;
  retrieval_sources: string[];
  gate_policy: string;
  workflow_loop?: string | null;
  skills?: string[];
}

export interface Run {
  id: string;
  created_at: string;
  worker: string;
  caller: string | null;
  key_name: string | null;
  model: string | null;
  provider: string | null;
  prompt: string;
  gate: string | null;
  state: RunState;
  pid: number | null;
  os_pid?: number | null;
  elapsed_ms: number | null;
  gate_passed: boolean | null;
  gate_status?: string | null;
  worktree_path?: string | null;
  cost_tier?: string | null;
  budget_approved?: boolean | null;
  error: string | null;
  output: string | null;
  task_class: string | null;
  receipt_id: string | null;
  cooked?: CookedPromptInfo | null;
  steps?: SessionStep[];
  fanout_group?: string | null;
  failover_from?: string | null;
  escalation_from?: string | null;
  sandbox_tier?: string | null;
  complexity_tier?: string | null;
  spec_id?: string | null;
  live_api?: boolean;
  tokens_in?: number | null;
  tokens_out?: number | null;
  cognitive_mode?: CognitiveMode | null;
  recall_hits?: string[];
  stall_count?: number;
}

export interface Overview {
  running: number;
  live_workers: number;
  completed_24h: number;
  failed_24h: number;
  avg_duration_s: number | null;
  cost_24h_usd: number | null;
  calls_24h: number | null;
  cpu_pct: number | null;
}

export interface WorkerStatus {
  name: string;
  status: 'active' | 'idle' | 'down' | 'unchecked';
  calls_24h: number;
  ok_24h: number;
  key: string | null;
  provider?: string;
  cooling_remaining_s?: number;
  rpm_limit?: number;
  inflight?: number;
  cost_tier?: string | null;
  source?: string | null;
  fail_count?: number;
  last_used_at?: number;
  observed_rpm_limit?: number | null;
  observed_rpm_remaining?: number | null;
}

export interface LiveWorker {
  pid: number;
  worker: string;
  caller: string | null;
  key: string | null;
  model: string | null;
  provider: string | null;
  run_id: string | null;
  task: string;
  started: number;
  elapsed_s: number;
  fanout_group?: string | null;
}

export interface SessionRow {
  id: string;
  ts: number;
  prompt: string;
  worker: string;
  caller: string | null;
  key: string | null;
  model?: string | null;
  state: string;
  duration_s: number;
  reason: string | null;
  output: string | null;
  receipt_id?: string | null;
  cooked?: CookedPromptInfo | null;
  steps?: SessionStep[];
  fanout_group?: string | null;
  failover_from?: string | null;
  live_api?: boolean;
  tokens_in?: number | null;
  tokens_out?: number | null;
  gate_status?: string | null;
  cost_tier?: string | null;
  escalation_from?: string | null;
  sandbox_tier?: string | null;
  complexity_tier?: string | null;
  spec_id?: string | null;
  cognitive_mode?: CognitiveMode | null;
  recall_hits?: string[];
  stall_count?: number;
}

export type JobHealth = 'healthy' | 'running' | 'crashed' | 'auto_healed' | 'paused';

export interface JobRow {
  name: string;
  source: string;
  scope?: string;
  read_only?: boolean;
  schedule: string;
  command: string;
  every_s: number | null;
  last: number | null;
  rc: number | null;
  paused: boolean | null;
  next_in_s: number | null;
  prompt: string | null;
  health: JobHealth;
  running_pid: number | null;
  crash_count: number;
  restart_count: number;
  auto_restart: boolean;
  last_error: string | null;
  log_tail: string[];
}

export interface LiveCronProcess {
  pid: number;
  job_name: string;
  source: string;
  command: string;
  cpu_pct: number;
  mem_mb: number;
  elapsed_s: number;
}

export interface RouterState {
  up: boolean;
  serve: boolean;
  proxy: boolean;
}

export interface SystemInfo {
  cpu_pct: number | null;
  load1: number | null;
  ram_used_gb: number | null;
  ram_total_gb: number | null;
  disk_used_gb: number | null;
  disk_total_gb: number | null;
  app_cpu_pct?: number | null;
  app_ram_gb?: number | null;
}

export interface TelemetryPoint {
  ts: number;
  cpu_pct: number;
  ram_pct: number;
  disk_pct: number;
  active_runs: number;
  rpm: number;
}

export interface ReadinessReport {
  daemon_ok?: boolean;
  dispatch_ready?: boolean;
  pi_installed: boolean;
  pi_path: string | null;
  mini_harness_ready: boolean;
  agents_count: number;
  free_keys_count: number;
  paid_keys_count: number;
  external_skills_count: number;
  indexed_cold_skills_count?: number;
  prompt_templates_count?: number;
  trusted_workspaces_count?: number;
  mcp_configured_agents?: string[];
  mode: string;
  recommendations: string[];
}

export interface OvernightTicket {
  id: string;
  title: string;
  prompt: string;
  repo_path: string | null;
  status: string;
  cost_tier: string;
  estimated_tokens: number;
  created_at: string;
  run_id: string | null;
  gate_status: string | null;
  summary: string | null;
}

export interface OvernightSummary {
  enabled: boolean;
  free_only: boolean;
  nightly_budget_usd: number;
  spent_today_usd: number;
  runs_tonight: number;
  max_runs_per_night: number;
  tickets: OvernightTicket[];
}

export interface WatchdogStatus {
  memory_pressure: 'normal' | 'warn' | 'critical' | string;
  ram_used_pct: number;
  disk_pressure: 'normal' | 'warn' | 'critical' | string;
  free_disk_gb: number;
  cpu_pct: number;
  max_concurrent_workers: number;
  active_workers: number;
  paused_reason: string | null;
  provider_rpm_used: Record<string, number>;
  subscription_burst_used: number;
  subscription_burst_cap: number;
}

export interface SandboxHealth {
  seatbelt_available: boolean;
  bwrap_available?: boolean;
  docker_available: boolean;
  docker_runtime: string | null;
  default_local_tier: string;
  default_overnight_tier: string;
}

export interface PathLease {
  run_id: string;
  repo_root: string;
  globs: string[];
  worktree_path: string;
  sandbox_tier: string;
  lease_state: string;
}

export interface MergeQueueItem {
  run_id: string;
  repo_root: string;
  branch_or_worktree: string;
  gate_cmd: string;
  status: string;
  attempt: number;
}

export interface SwarmSummary {
  max_concurrent: number;
  active_workers: number;
  queued_count: number;
  active_leases: PathLease[];
  merge_queue: MergeQueueItem[];
}

export interface ChannelBridgeStatus {
  id: string;
  label: string;
  transport: string;
  enabled: boolean;
  connected: boolean;
  session_key_prefix: string;
  description: string;
}

export interface GatewayMemorySummary {
  memory_path: string;
  steering_dir: string;
  entries_count: number;
  channels: ChannelBridgeStatus[];
  recent_notes?: string[];
}

export interface SpecWaveTask {
  task_id: string;
  wave: number;
  title: string;
  path_globs: string[];
  gate_cmd: string;
  status: string;
}

export interface KiroSpecManifest {
  spec_id: string;
  title: string;
  goal: string;
  repo_root: string;
  requirements_md: string;
  design_md: string;
  tasks_dag: SpecWaveTask[];
  allowed_path_globs: string[];
  forbidden_actions: string[];
  gate_cmd: string;
  sandbox_tier: string;
  max_budget_usd: number;
  sha256_digest: string;
  approved_at: string | null;
  status: 'draft' | 'approved' | 'running' | 'completed' | 'blocked' | string;
  created_at: string;
}

export interface Snapshot {
  ts: number;
  overview: Overview;
  workers: WorkerStatus[];
  workers_live: LiveWorker[];
  sessions: SessionRow[];
  jobs: JobRow[];
  cron_live: LiveCronProcess[];
  router: RouterState;
  system: SystemInfo;
  telemetry?: TelemetryPoint[];
  readiness?: ReadinessReport;
  overnight?: OvernightSummary;
  watchdog?: WatchdogStatus;
  sandbox?: SandboxHealth;
  swarm?: SwarmSummary;
  gateway?: GatewayMemorySummary;
  specs?: KiroSpecManifest[];
  graphs?: GraphSpec[];
  graph_executions?: GraphExecutionState[];
  dispatch_events?: DispatchEvent[];
  trusted_workspaces?: TrustedWorkspace[];
  indexed_skills_count?: number;
  prompt_templates_count?: number;
  hermes?: HermesLearningSummary | null;
  learning_settings?: LearningSettings | null;
}

export interface DispatchEvent {
  event_id: string;
  ts: number;
  caller: string;
  router: string;
  worker: string;
  key_name?: string | null;
  provider?: string | null;
  graph_id?: string | null;
  run_id?: string | null;
  node_id?: string | null;
  status: string;
  sandbox_tier?: string | null;
}

export interface KeyRpmMetric {
  key_name: string;
  provider: string;
  rpm_limit: number;
  rpm_used: number;
  headroom: number;
  inflight: number;
  cooling_remaining_s: number;
  last_used_at: number;
  observed_rpm_limit?: number | null;
  observed_rpm_remaining?: number | null;
}

export interface RpmCheckResult {
  allowed: boolean;
  provider: string;
  rpm_limit: number;
  rpm_used: number;
  headroom: number;
  cooling_keys: number;
  recommended_key?: string | null;
  recommended_wait_s: number;
  keys: KeyRpmMetric[];
}

export type GraphNodeKind = 'agent' | 'gate' | 'human_checkpoint' | 'nested_graph';

export interface GraphNode {
  id: string;
  label: string;
  kind: GraphNodeKind;
  prompt?: string | null;
  worker_id?: string | null;
  gate_cmd?: string | null;
  nested_graph_id?: string | null;
  sandbox_tier?: string | null;
  x: number;
  y: number;
  path_globs?: string[];
  cognitive_mode?: CognitiveMode | null;
}

export type EdgeCondition = 'always' | 'gate_passed' | 'output_contains' | 'on_failure_retry';

export interface GraphEdge {
  from: string;
  to: string;
  condition: EdgeCondition;
  match_pattern?: string | null;
  max_iterations: number;
}

export interface GraphSpec {
  id: string;
  name: string;
  description: string;
  created_at: string;
  sha256_digest: string;
  max_global_iterations: number;
  nodes: GraphNode[];
  edges: GraphEdge[];
}

export type GraphExecutionStatus =
  | 'pending'
  | 'running'
  | 'waiting_human'
  | 'completed'
  | 'failed';

export interface HumanCheckpointPrompt {
  node_id: string;
  label: string;
  message: string;
  created_at: string;
}

export interface GraphNodeResult {
  node_id: string;
  status: string;
  run_id?: string | null;
  output?: string | null;
  gate_passed?: boolean | null;
  attempts: number;
}

export interface GraphExecutionState {
  execution_id: string;
  graph_id: string;
  graph_name: string;
  status: GraphExecutionStatus;
  created_at: string;
  updated_at: string;
  current_wave: number;
  active_node_ids: string[];
  completed_node_ids: string[];
  node_results: Record<string, GraphNodeResult>;
  edge_retry_counts: Record<string, number>;
  waiting_checkpoint?: HumanCheckpointPrompt | null;
  error?: string | null;
}

export interface ReceiptSelection {
  worker: string;
  model: string | null;
  effort: string | null;
  gate: string | null;
  reason: string;
}

export interface ReceiptExclusion {
  candidate_id: string;
  code: string;
  evidence: string;
}

export interface Receipt {
  receipt_id: string;
  context_hash: string;
  catalog_hash: string;
  policy_hash: string;
  pool_hash: string;
  registry_hash: string;
  phase: string;
  selected: ReceiptSelection | null;
  alternatives: ReceiptSelection[];
  exclusions: ReceiptExclusion[];
  abstention: string | null;
  created_at: string;
  caller?: string | null;
  cooked?: CookedPromptInfo | null;
}

export interface DiscoveredWorker {
  id: string;
  agent: string;
  key_name: string | null;
  provider: string;
  base_url: string | null;
  model: string | null;
  write_access: boolean;
  path: string | null;
  cost_tier?: string;
}

export interface KeychainSlotMeta {
  slot: string;
  provider: string;
  label: string;
  cost_tier: string;
  rpm_limit: number | null;
  base_url: string | null;
  model: string | null;
}

export interface DiscoveryData {
  agents: Agent[];
  keys: Record<string, string[]>;
  providers: Record<string, Provider>;
  library_dirs: string[];
  ssh_hosts: string[];
  git_projects: string[];
  browsers: string[];
  keychain_slots?: KeychainSlotMeta[];
}

export interface SelfConfigTarget {
  target: string;
  scope: 'global' | 'light-pointer' | 'native-mcp' | 'session-hook';
  path: string;
  status: 'ready' | 'applied' | 'skipped';
  reason: string;
  snippet: string;
}

export interface SelfConfigPlan {
  os: string;
  preferred_root: string;
  strategy: string;
  targets: SelfConfigTarget[];
}

export interface CapabilitiesInfo {
  live_gemini_available: boolean;
  discovered_providers: string[];
  rust_core_present: boolean;
  runtime: 'node-preview' | 'rust-core' | 'static-sandbox';
}

export interface TrustedWorkspace {
  path: string;
  project_hash: string;
  config_sha256: string;
  profiles: string[];
  trusted_at: string;
  status?: 'trusted' | 'digest_changed' | 'untrusted';
}

export interface WorkspaceTrustCheck {
  trusted: boolean;
  reason: string;
  project_hash: string;
  config_sha256?: string | null;
  profiles: string[];
}

export interface DoctorReport {
  ok: boolean;
  daemon_ok: boolean;
  dispatch_ready: boolean;
  token_ok: boolean;
  needs_keys: boolean;
  port: number;
  agents: number;
  keys: number;
  workers: number;
  readiness: ReadinessReport;
  workspace_trust?: WorkspaceTrustCheck | null;
}

export interface SkillIndexEntry {
  id: string;
  name: string;
  description: string;
  vault_root: string;
  path: string;
  source: string;
  tags: string[];
  byte_len: number;
  token_estimate: number;
  sha256: string;
}

export interface SkillDocument {
  id: string;
  name: string;
  description: string;
  source: string;
  path: string;
  body: string;
  truncated: boolean;
  total_bytes: number;
}

export interface PromptTemplate {
  id: string;
  title: string;
  category: string;
  description: string;
  variables: string[];
  template: string;
  recommended_gate: string;
  capabilities: string[];
  source: string;
}

export interface RenderedPrompt {
  template_id: string;
  title: string;
  rendered_prompt: string;
  recommended_gate: string;
  capabilities: string[];
  missing_variables: string[];
}

export type CognitiveMode = 'gather' | 'plan' | 'decide' | 'execute' | 'verify' | 'monitor';

export interface DevelopmentStageSignals {
  git_dirty_files: number;
  recent_failures_on_targets: number;
  has_active_spec: boolean;
  complexity_tier: string;
  matched_paths: string[];
  rationale: string;
}

export interface LearningSettings {
  auto_promote_dag: boolean;
  hermes_auto_propose: boolean;
  hermes_auto_apply_passed: boolean;
  stall_timeout_s: number;
  owner_channel_ids: string[];
}

export interface RoutingPrior {
  key: string;
  cognitive_mode: string;
  task_class: string;
  worker: string;
  model: string | null;
  attempts: number;
  successes: number;
  stalls: number;
  avg_elapsed_ms: number;
  updated_at: number;
}

export interface SkillPatchProposal {
  id: string;
  created_at: string;
  status: 'pending' | 'applied' | 'rejected' | string;
  target_path: string;
  title: string;
  rationale: string;
  diff_text: string;
  trigger_signature: string;
}

export interface HermesLearningSummary {
  enabled: boolean;
  auto_apply_passed: boolean;
  fts_indexed_runs: number;
  priors_count: number;
  pending_proposals: number;
  applied_proposals: number;
  stalled_runs_detected: number;
  priors: RoutingPrior[];
  proposals: SkillPatchProposal[];
}

export interface CriticalPathNodeMetric {
  node_id: string;
  label: string;
  est_ms: number;
  earliest_start_ms: number;
  earliest_finish_ms: number;
  latest_start_ms: number;
  slack_ms: number;
  on_critical_path: boolean;
}

export interface CriticalPathSummary {
  graph_id: string;
  total_est_ms: number;
  wave_count: number;
  critical_node_ids: string[];
  waves: string[][];
  nodes: CriticalPathNodeMetric[];
}

export interface ChopEvalMetrics {
  strategy: string;
  prompts_evaluated: number;
  gate_pass_rate: number;
  avg_makespan_ms: number;
  total_tokens: number;
  rpm_calls: number;
  path_lease_overlap_rate: number;
  valid_dag_rate: number;
  auto_promoted_count: number;
}

export interface ChopEvalCaseResult {
  id: string;
  title: string;
  cognitive_mode: CognitiveMode;
  auto_promoted: boolean;
  branch_count: number;
  single_shot_ms: number;
  structural_ms: number;
  llm_planner_ms: number;
  structural_overlap_count: number;
  llm_overlap_count: number;
  gate_passed: boolean;
}

export interface ChopEvalReport {
  evaluated_at: string;
  live_api_used: boolean;
  recommended_default: string;
  strategies: ChopEvalMetrics[];
  cases: ChopEvalCaseResult[];
}

export interface StatusHeartbeat {
  ts: number;
  running: number;
  live_workers: number;
  completed_24h: number;
  failed_24h: number;
  waiting_checkpoints: number;
  pending_tickets: number;
  pending_proposals: number;
  rpm_used_total: number;
  ram_used_pct: number;
  rss_mb: number;
}

export interface HygieneReport {
  pruned_runs: number;
  pruned_receipts: number;
  pruned_worktrees: number;
  deduped_memory_lines: number;
  vacuumed: boolean;
  ran_at: string;
}

export interface AlwaysLoadedFile {
  name: string;
  path: string;
  bytes: number;
  est_tokens: number;
  scope: 'workspace' | 'global' | string;
  bloated: boolean;
}

export interface SkillUsageStat {
  id: string;
  name: string;
  kind: string;
  source_kind: string;
  skill_path: string;
  est_tokens: number;
  bytes: number;
  suggested_count: number;
  read_count: number;
  last_used_at: number | null;
  days_since_use: number | null;
  status: 'active' | 'stale_unused' | 'oversized' | 'duplicate' | 'cold_archive' | string;
}

export interface CheckFinding {
  kind: 'stale_unused' | 'oversized' | 'duplicate_trigger' | 'bloated_config' | string;
  severity: 'warn' | 'info' | string;
  name: string;
  path: string;
  bytes: number;
  est_tokens: number;
  days_unused: number | null;
  reason: string;
  suggested_action: string;
}

export interface ArchivedSkillRecord {
  id: string;
  name: string;
  original_path: string;
  archive_path: string;
  archived_at: string;
  sha256: string;
  est_tokens: number;
  bytes: number;
}

export interface CheckSummary {
  always_loaded_bytes: number;
  always_loaded_tokens: number;
  active_skills_count: number;
  cold_archive_count: number;
  stale_count: number;
  oversized_count: number;
  duplicate_count: number;
  reclaimable_bytes: number;
  reclaimable_tokens: number;
}

export interface BriefHit {
  id: string;
  kind: string;
  name: string;
  one_line: string;
  path: string;
  why: string;
  score: number;
}

export interface BriefResponse {
  task: string;
  abstained: boolean;
  hits: BriefHit[];
  reranked: boolean;
  past_failures: Array<{ run_id: string; worker: string; error: string }>;
}

export interface CheckReport {
  scanned_path: string;
  generated_at: string;
  summary: CheckSummary;
  always_loaded_files: AlwaysLoadedFile[];
  findings: CheckFinding[];
  skill_stats: SkillUsageStat[];
  archived: ArchivedSkillRecord[];
  suggested_commands: string[];
  brief?: BriefResponse | null;
}

export interface ArchiveApplyResult {
  ok: boolean;
  archived: ArchivedSkillRecord[];
  skipped: string[];
  report: CheckReport;
}

export interface RestoreSkillResult {
  ok: boolean;
  restored: ArchivedSkillRecord;
  report: CheckReport;
}

