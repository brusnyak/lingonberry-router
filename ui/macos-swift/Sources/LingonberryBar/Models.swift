import Foundation

// MARK: - Snapshot (GET /api/snapshot)

struct Snapshot: Codable {
    let ts: Double
    let overview: Overview
    let workers: [WorkerStatus]
    let workers_live: [LiveWorker]
    let sessions: [SessionRow]
    let jobs: [JobRow]
    let cron_live: [CronJob]
    let router: RouterState
    let system: SystemInfo
    let telemetry: [TelemetryPoint]
    let readiness: ReadinessReport?
    let overnight: OvernightSummary?
    let watchdog: WatchdogStatus?
    let sandbox: SandboxHealth?
    let swarm: SwarmSummary?
    let gateway: GatewayMemorySummary?
    let specs: [KiroSpecManifest]?
    let graphs: [GraphSpec]?
    let graph_executions: [GraphExecutionState]?
    let dispatch_events: [DispatchEvent]?
    let trusted_workspaces: [TrustedWorkspace]?
    let indexed_skills_count: Int?
    let prompt_templates_count: Int?
    let hermes: HermesLearningSummary?
    let selection_summary: SelectionSummary?
}

struct Overview: Codable {
    let running: Int
    let live_workers: Int
    let completed_24h: Int
    let failed_24h: Int
    let avg_duration_s: Double?
    let cost_24h_usd: Double?
    let calls_24h: Int?
    let cpu_pct: Double?
}

struct WorkerStatus: Codable, Identifiable {
    let name: String
    let status: String
    let calls_24h: Int
    let ok_24h: Int
    let key: String?
    let provider: String?
    let cooling_remaining_s: UInt64
    let rpm_limit: Int
    let inflight: Int
    let cost_tier: String?
    let source: String?
    let fail_count: Int?
    let last_used_at: Double?
    let observed_rpm_limit: Int?
    let observed_rpm_remaining: Int?
    let success_rate_24h: Double?
    let top_error_24h: String?
    let configured_model: String?
    let healthy: Bool?

    var id: String { name }
    var isCooling: Bool { cooling_remaining_s > 0 }
}

struct LiveWorker: Codable, Identifiable {
    let pid: Int
    let worker: String
    let caller: String?
    let key: String?
    let model: String?
    let provider: String?
    let run_id: String?
    let task: String
    let started: Double
    let elapsed_s: Double
    let fanout_group: String?

    var id: String { run_id ?? "\(pid)-\(worker)" }
}

struct SessionRow: Codable, Identifiable {
    let id: String
    let ts: Double
    let prompt: String
    let worker: String
    let caller: String?
    let key: String?
    let model: String?
    let provider: String?
    let state: String
    let duration_s: Double
    let reason: String?
    let output: String?
    let receipt_id: String?
    let cooked: CookedPromptInfo?
    let steps: [SessionStep]
    let fanout_group: String?
    let failover_from: String?
    let tokens_in: Int?
    let tokens_out: Int?
    let gate_status: String?
    let cost_tier: String?
    let escalation_from: String?
    let sandbox_tier: String?
    let complexity_tier: String?
    let spec_id: String?
    let cognitive_mode: String?
    let recall_hits: [String]?
    let stall_count: Int?
    let failure_class: String?
    let log_path: String?
    let worktree_path: String?
    let worktree_status: String?
}

struct SessionStep: Codable, Identifiable {
    let ts: Double
    let stage: String
    let title: String
    let detail: String
    let tone: String

    var id: String { "\(ts)-\(stage)-\(title)" }
}

struct CookedPromptInfo: Codable {
    let raw_prompt: String
    let cooked_prompt: String
    let task_class: String
    let selected_skill: String
    let selected_command: String
    let selected_hook: String
    let retrieval_sources: [String]
    let gate_policy: String
    let workflow_loop: String?
    let skills: [String]?
}

struct JobRow: Codable, Identifiable {
    let name: String
    let every_s: Int?
    let schedule: String?
    let command: String?
    let prompt: String?
    let source: String?
    let scope: String?
    let read_only: Bool?
    let auto_restart: Bool?
    let health: String?
    let crash_count: Int?
    let last: Double?
    let rc: Int?
    let paused: Bool?
    let next_in_s: Int?
    let running_pid: Int?
    let restart_count: Int?
    let last_error: String?
    let log_tail: [String]?

    var id: String { name }
    var isReadOnly: Bool { (read_only ?? false) || scope == "discovered" }

    var nextRun: String {
        if isReadOnly { return "host-monitored" }
        guard let n = next_in_s else { return paused == true ? "paused" : "manual" }
        if n >= 3600 { return String(format: "in %dh %02dm", n / 3600, (n % 3600) / 60) }
        if n >= 60 { return "in \(n / 60)m \(n % 60)s" }
        return "in \(n)s"
    }

    var lastRun: String {
        guard let l = last else { return "never" }
        let f = DateFormatter()
        f.dateFormat = "HH:mm"
        return f.string(from: Date(timeIntervalSince1970: l))
    }
}

struct CronJob: Codable, Identifiable {
    let pid: Int
    let job_name: String
    let source: String
    let command: String
    let cpu_pct: Double
    let mem_mb: Double?
    let elapsed_s: UInt64

    var id: String { "\(pid)-\(job_name)" }
}

struct RouterState: Codable {
    let up: Bool
    let serve: Bool
    let proxy: Bool
}

struct SystemInfo: Codable {
    let cpu_pct: Double?
    let load1: Double?
    let ram_used_gb: Double?
    let ram_total_gb: Double?
    let disk_used_gb: Double?
    let disk_total_gb: Double?
    let app_cpu_pct: Double?
    let app_ram_gb: Double?
}

struct TelemetryPoint: Codable {
    let ts: Double
    let cpu_pct: Double
    let ram_pct: Double
    let disk_pct: Double
    let active_runs: Int
    let rpm: Int
}

// MARK: - Readiness, Self-Config & Overnight

struct ReadinessReport: Codable {
    let daemon_ok: Bool?
    let dispatch_ready: Bool?
    let pi_installed: Bool
    let pi_path: String?
    let mini_harness_ready: Bool
    let agents_count: Int
    let free_keys_count: Int
    let paid_keys_count: Int
    let external_skills_count: Int
    let indexed_cold_skills_count: Int?
    let prompt_templates_count: Int?
    let trusted_workspaces_count: Int?
    let mcp_configured_agents: [String]?
    let mode: String
    let recommendations: [String]
}

struct ReadinessEndpointResponse: Codable {
    let readiness: ReadinessReport
    let pi_install_cmd: String?
}

struct TrustedWorkspace: Codable, Identifiable {
    let path: String
    let project_hash: String
    let config_sha256: String?
    let fnox_sha256: String?
    let manifest_sha256: String?
    let profiles: [String]
    let trusted_at: String
    let last_verified_at: String?

    var id: String { project_hash }

    enum CodingKeys: String, CodingKey {
        case path, project_hash, config_sha256, fnox_sha256, manifest_sha256, profiles, fnox_profiles, trusted_at, last_verified_at
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        path = try c.decode(String.self, forKey: .path)
        project_hash = try c.decode(String.self, forKey: .project_hash)
        config_sha256 = try c.decodeIfPresent(String.self, forKey: .config_sha256)
        fnox_sha256 = try c.decodeIfPresent(String.self, forKey: .fnox_sha256)
        manifest_sha256 = try c.decodeIfPresent(String.self, forKey: .manifest_sha256)
        if let p = try c.decodeIfPresent([String].self, forKey: .profiles) {
            profiles = p
        } else if let fp = try c.decodeIfPresent([String].self, forKey: .fnox_profiles) {
            profiles = fp
        } else {
            profiles = []
        }
        trusted_at = try c.decode(String.self, forKey: .trusted_at)
        last_verified_at = try c.decodeIfPresent(String.self, forKey: .last_verified_at)
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(path, forKey: .path)
        try c.encode(project_hash, forKey: .project_hash)
        try c.encodeIfPresent(config_sha256, forKey: .config_sha256)
        try c.encodeIfPresent(fnox_sha256, forKey: .fnox_sha256)
        try c.encodeIfPresent(manifest_sha256, forKey: .manifest_sha256)
        try c.encode(profiles, forKey: .profiles)
        try c.encode(trusted_at, forKey: .trusted_at)
        try c.encodeIfPresent(last_verified_at, forKey: .last_verified_at)
    }
}

struct WorkspaceTrustCheck: Codable {
    let trusted: Bool
    let reason: String
    let project_hash: String
    let config_sha256: String?
    let status: String?
    let profiles: [String]

    enum CodingKeys: String, CodingKey {
        case trusted, reason, project_hash, config_sha256, status, profiles, fnox_profiles
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        trusted = try c.decode(Bool.self, forKey: .trusted)
        reason = try c.decode(String.self, forKey: .reason)
        project_hash = try c.decode(String.self, forKey: .project_hash)
        config_sha256 = try c.decodeIfPresent(String.self, forKey: .config_sha256)
        status = try c.decodeIfPresent(String.self, forKey: .status)
        if let p = try c.decodeIfPresent([String].self, forKey: .profiles) {
            profiles = p
        } else if let fp = try c.decodeIfPresent([String].self, forKey: .fnox_profiles) {
            profiles = fp
        } else {
            profiles = []
        }
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(trusted, forKey: .trusted)
        try c.encode(reason, forKey: .reason)
        try c.encode(project_hash, forKey: .project_hash)
        try c.encodeIfPresent(config_sha256, forKey: .config_sha256)
        try c.encodeIfPresent(status, forKey: .status)
        try c.encode(profiles, forKey: .profiles)
    }
}

struct DoctorWorkerHealth: Codable, Identifiable {
    let id: String
    let agent: String?
    let provider: String?
    let configured_model: String?
    let can_answer: Bool
    let healthy: Bool
    let total_24h: Int
    let ok_24h: Int
    let fail_24h: Int
    let success_rate_24h: Double?
    let top_error_24h: String?
}

struct DoctorResponse: Codable {
    let ok: Bool
    let daemon_ok: Bool
    let dispatch_ready: Bool
    let all_workers_can_answer: Bool?
    let token_ok: Bool
    let needs_keys: Bool
    let port: Int
    let agents: Int
    let keys: Int
    let workers: Int
    let worker_health: [DoctorWorkerHealth]?
    let readiness: ReadinessReport
    let workspace_trust: WorkspaceTrustCheck?
}

struct SkillIndexEntry: Codable, Identifiable {
    let id: String
    let name: String
    let description: String
    let vault_path: String
    let skill_path: String
    let source_kind: String
    let kind: String?
    let tags: [String]
    let aliases: [String]?
    let invocation: String?
    let gate: String?
    let est_tokens: Int
    let sha256: String
    let score: Double?

    enum CodingKeys: String, CodingKey {
        case id, name, description, vault_path, vault_root, skill_path, path, source_kind, source, kind, tags, aliases, invocation, gate, est_tokens, token_estimate, sha256, score
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        name = try c.decode(String.self, forKey: .name)
        description = try c.decode(String.self, forKey: .description)
        vault_path = (try? c.decode(String.self, forKey: .vault_path)) ?? (try? c.decode(String.self, forKey: .vault_root)) ?? ""
        skill_path = (try? c.decode(String.self, forKey: .skill_path)) ?? (try? c.decode(String.self, forKey: .path)) ?? ""
        source_kind = (try? c.decode(String.self, forKey: .source_kind)) ?? (try? c.decode(String.self, forKey: .source)) ?? "cold_vault"
        kind = try? c.decodeIfPresent(String.self, forKey: .kind)
        tags = (try? c.decode([String].self, forKey: .tags)) ?? []
        aliases = try? c.decodeIfPresent([String].self, forKey: .aliases)
        invocation = try? c.decodeIfPresent(String.self, forKey: .invocation)
        gate = try? c.decodeIfPresent(String.self, forKey: .gate)
        est_tokens = (try? c.decode(Int.self, forKey: .est_tokens)) ?? (try? c.decode(Int.self, forKey: .token_estimate)) ?? 0
        sha256 = (try? c.decode(String.self, forKey: .sha256)) ?? ""
        score = try? c.decodeIfPresent(Double.self, forKey: .score)
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(name, forKey: .name)
        try c.encode(description, forKey: .description)
        try c.encode(vault_path, forKey: .vault_path)
        try c.encode(skill_path, forKey: .skill_path)
        try c.encode(source_kind, forKey: .source_kind)
        try c.encodeIfPresent(kind, forKey: .kind)
        try c.encode(tags, forKey: .tags)
        try c.encodeIfPresent(aliases, forKey: .aliases)
        try c.encodeIfPresent(invocation, forKey: .invocation)
        try c.encodeIfPresent(gate, forKey: .gate)
        try c.encode(est_tokens, forKey: .est_tokens)
        try c.encode(sha256, forKey: .sha256)
        try c.encodeIfPresent(score, forKey: .score)
    }
}

struct SkillsSearchResponse: Codable {
    let query: String
    let total_indexed: Int
    let results: [SkillIndexEntry]
}

struct PromptVariable: Codable, Hashable {
    let name: String
    let description: String
    let required: Bool
    let default_value: String?
}

struct PromptTemplate: Codable, Identifiable {
    let id: String
    let title: String
    let category: String
    let description: String
    let task_class: String?
    let variables: [PromptVariable]
    let template: String
    let recommended_gate: String
    let required_capabilities: [String]
    let source: String

    enum CodingKeys: String, CodingKey {
        case id, title, category, description, task_class, variables, template, recommended_gate, required_capabilities, capabilities, source
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        title = try c.decode(String.self, forKey: .title)
        category = try c.decode(String.self, forKey: .category)
        description = try c.decode(String.self, forKey: .description)
        task_class = try c.decodeIfPresent(String.self, forKey: .task_class)
        if let vars = try? c.decode([PromptVariable].self, forKey: .variables) {
            variables = vars
        } else if let strVars = try? c.decode([String].self, forKey: .variables) {
            variables = strVars.map { PromptVariable(name: $0, description: "", required: false, default_value: nil) }
        } else {
            variables = []
        }
        template = try c.decode(String.self, forKey: .template)
        recommended_gate = try c.decode(String.self, forKey: .recommended_gate)
        required_capabilities = (try? c.decode([String].self, forKey: .required_capabilities))
            ?? (try? c.decode([String].self, forKey: .capabilities))
            ?? []
        source = try c.decode(String.self, forKey: .source)
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(title, forKey: .title)
        try c.encode(category, forKey: .category)
        try c.encode(description, forKey: .description)
        try c.encodeIfPresent(task_class, forKey: .task_class)
        try c.encode(variables, forKey: .variables)
        try c.encode(template, forKey: .template)
        try c.encode(recommended_gate, forKey: .recommended_gate)
        try c.encode(required_capabilities, forKey: .required_capabilities)
        try c.encode(source, forKey: .source)
    }
}

struct PromptsListResponse: Codable {
    let prompts: [PromptTemplate]
}

struct RenderedPrompt: Codable {
    let template_id: String
    let title: String
    let task_class: String
    let recommended_gate: String
    let rendered_prompt: String
    let missing_variables: [String]
}

struct RenderedPromptResponse: Codable {
    let ok: Bool?
    let rendered: RenderedPrompt?
    let error: String?
}

struct HygieneReport: Codable {
    let pruned_runs: Int
    let pruned_receipts: Int
    let pruned_worktrees: Int
    let deduped_memory_lines: Int
    let vacuumed: Bool
    let ran_at: String
    let vector_index_status: String?

    enum CodingKeys: String, CodingKey {
        case pruned_runs, deleted_runs, pruned_receipts, deleted_receipts, pruned_worktrees, worktrees_removed, deduped_memory_lines, memory_hashes_tracked, vacuumed, ran_at, vector_index_status
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        pruned_runs = (try? c.decode(Int.self, forKey: .pruned_runs)) ?? (try? c.decode(Int.self, forKey: .deleted_runs)) ?? 0
        pruned_receipts = (try? c.decode(Int.self, forKey: .pruned_receipts)) ?? (try? c.decode(Int.self, forKey: .deleted_receipts)) ?? 0
        pruned_worktrees = (try? c.decode(Int.self, forKey: .pruned_worktrees)) ?? (try? c.decode(Int.self, forKey: .worktrees_removed)) ?? 0
        deduped_memory_lines = (try? c.decode(Int.self, forKey: .deduped_memory_lines)) ?? (try? c.decode(Int.self, forKey: .memory_hashes_tracked)) ?? 0
        vacuumed = (try? c.decode(Bool.self, forKey: .vacuumed)) ?? false
        ran_at = (try? c.decode(String.self, forKey: .ran_at)) ?? ""
        vector_index_status = try? c.decodeIfPresent(String.self, forKey: .vector_index_status)
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(pruned_runs, forKey: .pruned_runs)
        try c.encode(pruned_receipts, forKey: .pruned_receipts)
        try c.encode(pruned_worktrees, forKey: .pruned_worktrees)
        try c.encode(deduped_memory_lines, forKey: .deduped_memory_lines)
        try c.encode(vacuumed, forKey: .vacuumed)
        try c.encode(ran_at, forKey: .ran_at)
        try c.encodeIfPresent(vector_index_status, forKey: .vector_index_status)
    }
}

struct OvernightTicket: Codable, Identifiable {
    let id: String
    let title: String
    let prompt: String
    let repo_path: String?
    let status: String
    let cost_tier: String
    let estimated_tokens: Int
    let created_at: String
    let run_id: String?
    let gate_status: String?
    let summary: String?
}

struct OvernightSummary: Codable {
    let enabled: Bool
    let free_only: Bool
    let nightly_budget_usd: Double
    let spent_today_usd: Double
    let runs_tonight: Int
    let max_runs_per_night: Int
    let tickets: [OvernightTicket]
}

struct SelfConfigTarget: Codable, Identifiable {
    let target: String
    let scope: String
    let path: String
    let status: String
    let reason: String
    let snippet: String

    var id: String { path }
}

struct SelfConfigPlan: Codable {
    let os: String
    let preferred_root: String
    let strategy: String
    let targets: [SelfConfigTarget]
}

// MARK: - Discovery & Keychain

struct DiscoverData: Codable {
    let agents: [AgentInfo]
    let keys: [String: [String]]
    let providers: [String: ProviderInfo]
    let library_dirs: [String]
    let ssh_hosts: [String]
    let git_projects: [String]
    let browsers: [String]
    let keychain_slots: [KeychainSlotMeta]?
}

struct AgentInfo: Codable, Identifiable {
    let id: String
    let path: String?
}

struct ProviderInfo: Codable {
    let id: String
    let base_url: String
    let style: String?
}

struct KeychainSlotMeta: Codable, Identifiable {
    let slot: String
    let provider: String
    let label: String
    let cost_tier: String
    let rpm_limit: Int?
    let base_url: String?
    let model: String?

    var id: String { slot }
}

// MARK: - Route receipt (POST /api/route)

struct Receipt: Codable {
    let receipt_id: String
    let context_hash: String
    let catalog_hash: String
    let policy_hash: String
    let pool_hash: String
    let registry_hash: String
    let phase: String
    let selected: ReceiptSelection?
    let alternatives: [ReceiptSelection]
    let exclusions: [ReceiptExclusion]
    let abstention: String?
    let created_at: String
    let caller: String?
    let cooked: CookedPromptInfo?
}

struct ReceiptSelection: Codable {
    let worker: String
    let model: String?
    let provider: String?
    let effort: String?
    let gate: String?
    let reason: String
}

struct ReceiptExclusion: Codable {
    let candidate_id: String
    let code: String
    let evidence: String
}

// MARK: - Run

struct RunRow: Codable, Identifiable {
    let id: String
    let created_at: String
    let worker: String
    let caller: String?
    let key_name: String?
    let model: String?
    let provider: String?
    let prompt: String
    let gate: String?
    let state: String
    let pid: Int?
    let elapsed_ms: Int?
    let gate_passed: Bool?
    let gate_status: String?
    let worktree_path: String?
    let cost_tier: String?
    let budget_approved: Bool?
    let error: String?
    let output: String?
    let task_class: String?
    let receipt_id: String?
    let tokens_in: Int?
    let tokens_out: Int?
    let failure_class: String?
    let log_path: String?
    let worktree_status: String?
}

struct RunLogResponse: Codable {
    let ok: Bool?
    let id: String
    let state: String
    let failure_class: String?
    let log_path: String?
    let log: String
    let worktree_path: String?
    let worktree_status: String?
    let changed_files: [String]
    let diff: String?
}

struct WorktreeActionResponse: Codable {
    let ok: Bool?
    let worktree_status: String?
    let error: String?
    let snapshot: Snapshot?
}

// MARK: - Keys (GET /api/keys)

struct KeyStatus: Codable, Identifiable {
    let name: String
    let status: String
    let calls_24h: Int
    let ok_24h: Int
    let key: String?
    let provider: String?
    let cooling_remaining_s: UInt64
    let rpm_limit: Int
    let inflight: Int

    var id: String { name }
    var isCooling: Bool { cooling_remaining_s > 0 }
}

// MARK: - Version

struct VersionResp: Codable {
    let pid: Int
    let version: String
    let exe_mtime: Double
}

// MARK: - API responses & bodies

struct APIErrorPayload: Codable {
    let ok: Bool?
    let error: String?
}

struct RunResponse: Codable {
    let run: RunRow
    let snapshot: Snapshot?
}

struct KeyAddResponse: Codable {
    let ok: Bool
    let slot: String?
    let models: [String]?
    let error: String?
    let snapshot: Snapshot?
}

struct KeyTestResponse: Codable {
    let ok: Bool
    let models: [String]?
    let error: String?
}

struct InstallPiResponse: Codable {
    let ok: Bool
    let error: String?
    let readiness: ReadinessReport?
    let snapshot: Snapshot?
}

struct OvernightActionResponse: Codable {
    let ok: Bool?
    let error: String?
    let overnight: OvernightSummary?
    let snapshot: Snapshot?
    let ticket: OvernightTicket?
}

struct JobActionResponse: Codable {
    let snapshot: Snapshot?
}

// MARK: - Watchdog, Tiered Sandbox, Swarm, Channels, Kiro Specs

struct WatchdogStatus: Codable {
    let memory_pressure: String
    let ram_used_pct: Double
    let disk_pressure: String
    let free_disk_gb: Double
    let cpu_pct: Double
    let max_concurrent_workers: Int
    let active_workers: Int
    let paused_reason: String?
    let provider_rpm_used: [String: Int]
    let subscription_burst_used: Int
    let subscription_burst_cap: Int
}

struct SandboxHealth: Codable {
    let seatbelt_available: Bool
    let docker_available: Bool
    let docker_runtime: String?
    let default_local_tier: String
    let default_overnight_tier: String
}

struct PathLease: Codable, Identifiable {
    let run_id: String
    let repo_root: String
    let globs: [String]
    let worktree_path: String
    let sandbox_tier: String
    let lease_state: String

    var id: String { run_id }
}

struct MergeQueueItem: Codable, Identifiable {
    let run_id: String
    let repo_root: String
    let branch_or_worktree: String
    let gate_cmd: String
    let status: String
    let attempt: Int

    var id: String { run_id }
}

struct SwarmSummary: Codable {
    let max_concurrent: Int
    let active_workers: Int
    let queued_count: Int
    let active_leases: [PathLease]
    let merge_queue: [MergeQueueItem]
}

struct ChannelBridgeStatus: Codable, Identifiable {
    let id: String
    let label: String
    let transport: String
    let enabled: Bool
    let connected: Bool
    let session_key_prefix: String
    let description: String
}

struct GatewayMemorySummary: Codable {
    let memory_path: String
    let steering_dir: String
    let entries_count: Int
    let channels: [ChannelBridgeStatus]
}

struct SpecWaveTask: Codable, Identifiable {
    let task_id: String
    let wave: Int
    let title: String
    let path_globs: [String]
    let gate_cmd: String
    let status: String

    var id: String { task_id }
}

struct KiroSpecManifest: Codable, Identifiable {
    let spec_id: String
    let title: String
    let goal: String
    let repo_root: String
    let requirements_md: String
    let design_md: String
    let tasks_dag: [SpecWaveTask]
    let allowed_path_globs: [String]
    let forbidden_actions: [String]
    let gate_cmd: String
    let sandbox_tier: String
    let max_budget_usd: Double
    let sha256_digest: String
    let approved_at: String?
    let status: String
    let created_at: String

    var id: String { spec_id }
}

struct SpecActionResponse: Codable {
    let ok: Bool?
    let error: String?
    let spec: KiroSpecManifest?
    let snapshot: Snapshot?
}

// MARK: - GraphBuilder, Dispatch Events, Preflight RPM Check

struct DispatchEvent: Codable, Identifiable {
    let event_id: String
    let ts: Double
    let caller: String
    let router: String
    let worker: String
    let key_name: String?
    let provider: String?
    let graph_id: String?
    let run_id: String?
    let node_id: String?
    let status: String
    let sandbox_tier: String?

    var id: String { event_id }
}

struct KeyRpmMetric: Codable, Identifiable {
    let key_name: String
    let provider: String
    let rpm_limit: Int
    let rpm_used: Int
    let headroom: Int
    let inflight: Int
    let cooling_remaining_s: UInt64
    let last_used_at: Double
    let observed_rpm_limit: Int?
    let observed_rpm_remaining: Int?

    var id: String { key_name }
}

struct RpmCheckResult: Codable {
    let allowed: Bool
    let provider: String
    let rpm_limit: Int
    let rpm_used: Int
    let headroom: Int
    let cooling_keys: Int
    let recommended_key: String?
    let recommended_wait_s: UInt64
    let keys: [KeyRpmMetric]
}

struct GraphNode: Codable, Identifiable {
    let id: String
    let label: String
    let kind: String
    let prompt: String?
    let worker_id: String?
    let gate_cmd: String?
    let nested_graph_id: String?
    let sandbox_tier: String?
    let path_globs: [String]?
    let cognitive_mode: String?
    let x: Double?
    let y: Double?
}

struct GraphEdge: Codable {
    let from: String
    let to: String
    let condition: String
    let match_pattern: String?
    let max_iterations: Int?
}

struct GraphSpec: Codable, Identifiable {
    let id: String
    let name: String
    let description: String
    let created_at: String
    let sha256_digest: String
    let max_global_iterations: Int?
    let nodes: [GraphNode]
    let edges: [GraphEdge]
}

struct HumanCheckpointPrompt: Codable {
    let node_id: String
    let label: String
    let message: String
    let created_at: String?
}

struct GraphNodeResult: Codable {
    let node_id: String
    let status: String
    let run_id: String?
    let output: String?
    let gate_passed: Bool?
    let attempts: Int?
}

struct GraphExecutionState: Codable, Identifiable {
    let execution_id: String
    let graph_id: String
    let graph_name: String
    let status: String
    let created_at: String
    let updated_at: String
    let current_wave: Int
    let active_node_ids: [String]
    let completed_node_ids: [String]
    let node_results: [String: GraphNodeResult]
    let edge_retry_counts: [String: Int]
    let waiting_checkpoint: HumanCheckpointPrompt?
    let error: String?

    var id: String { execution_id }
}

struct GraphActionResponse: Codable {
    let ok: Bool?
    let error: String?
    let execution: GraphExecutionState?
    let snapshot: Snapshot?
}

// MARK: - Lightweight Status Heartbeat, Hermes Learning Loop, Empirical Chop Eval & Critical Path

struct StatusHeartbeat: Codable {
    let ts: Double
    let running: Int
    let live_workers: Int
    let completed_24h: Int
    let failed_24h: Int
    let waiting_checkpoints: Int
    let pending_tickets: Int
    let pending_proposals: Int
    let rpm_used_total: Int
    let ram_used_pct: Double
    let rss_mb: Double
}

struct RoutingPrior: Codable, Identifiable {
    let key: String
    let cognitive_mode: String
    let task_class: String
    let worker: String
    let model: String?
    let attempts: Int
    let successes: Int
    let stalls: Int
    let avg_elapsed_ms: Double
    let updated_at: Double

    var id: String { key }
}

struct SkillPatchProposal: Codable, Identifiable {
    let id: String
    let created_at: String
    let status: String
    let target_path: String
    let title: String
    let rationale: String
    let diff_text: String
    let trigger_signature: String
}

struct HermesLearningSummary: Codable {
    let enabled: Bool
    let auto_apply_passed: Bool
    let fts_indexed_runs: Int
    let priors_count: Int
    let pending_proposals: Int
    let applied_proposals: Int
    let stalled_runs_detected: Int
    let priors: [RoutingPrior]
    let proposals: [SkillPatchProposal]
}

/// Mirrors core/src/types.rs SelectionSummary (serde snake_case).
struct SelectionSummary: Codable, Equatable {
    let skills: Int
    let commands: Int
    let hooks: Int
    let loops: Int
    let agents: Int
    let prompts: Int
    let suggested_total: Int
    let read_total: Int
    /// Defaults to empty when absent, matching Rust #[serde(default)].
    let recent_events: [SelectionEventRow]

    enum CodingKeys: String, CodingKey {
        case skills, commands, hooks, loops, agents, prompts, suggested_total, read_total, recent_events
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        skills = try c.decode(Int.self, forKey: .skills)
        commands = try c.decode(Int.self, forKey: .commands)
        hooks = try c.decode(Int.self, forKey: .hooks)
        loops = try c.decode(Int.self, forKey: .loops)
        agents = try c.decode(Int.self, forKey: .agents)
        prompts = try c.decode(Int.self, forKey: .prompts)
        suggested_total = try c.decode(Int.self, forKey: .suggested_total)
        read_total = try c.decode(Int.self, forKey: .read_total)
        recent_events = (try? c.decode([SelectionEventRow].self, forKey: .recent_events)) ?? []
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(skills, forKey: .skills)
        try c.encode(commands, forKey: .commands)
        try c.encode(hooks, forKey: .hooks)
        try c.encode(loops, forKey: .loops)
        try c.encode(agents, forKey: .agents)
        try c.encode(prompts, forKey: .prompts)
        try c.encode(suggested_total, forKey: .suggested_total)
        try c.encode(read_total, forKey: .read_total)
        try c.encode(recent_events, forKey: .recent_events)
    }
}

/// Mirrors core/src/types.rs SelectionEventRow.
struct SelectionEventRow: Codable, Equatable {
    let ts: Double
    let event_kind: String // "suggested" | "read"
    let skill_name: String?
    let skill_id: String?
    let query_preview: String?
}

struct HermesActionResponse: Codable {
    let ok: Bool?
    let error: String?
    let proposal: SkillPatchProposal?
    let snapshot: Snapshot?
}

struct CriticalPathNodeMetric: Codable, Identifiable {
    let node_id: String
    let label: String
    let est_ms: Int
    let earliest_start_ms: Int
    let earliest_finish_ms: Int
    let latest_start_ms: Int
    let slack_ms: Int
    let on_critical_path: Bool

    var id: String { node_id }
}

struct CriticalPathSummary: Codable {
    let graph_id: String
    let total_est_ms: Int
    let wave_count: Int
    let critical_node_ids: [String]
    let waves: [[String]]
    let nodes: [CriticalPathNodeMetric]
}

struct GraphExportResponse: Codable {
    let ok: Bool?
    let graph_id: String
    let format: String
    let content: String
}

struct ChopEvalMetrics: Codable, Identifiable {
    let strategy: String
    let prompts_evaluated: Int
    let gate_pass_rate: Double
    let avg_makespan_ms: Double
    let total_tokens: Int
    let rpm_calls: Int
    let path_lease_overlap_rate: Double
    let valid_dag_rate: Double
    let auto_promoted_count: Int

    var id: String { strategy }
}

struct ChopEvalCaseResult: Codable, Identifiable {
    let id: String
    let title: String
    let cognitive_mode: String
    let auto_promoted: Bool
    let branch_count: Int
    let single_shot_ms: Int
    let structural_ms: Int
    let llm_planner_ms: Int
    let structural_overlap_count: Int
    let llm_overlap_count: Int
    let gate_passed: Bool
}

struct ChopEvalReport: Codable {
    let evaluated_at: String
    let live_api_used: Bool
    let recommended_default: String
    let strategies: [ChopEvalMetrics]
    let cases: [ChopEvalCaseResult]
}

// MARK: - Compact Asset Brief (GET /api/brief)

struct BriefHit: Codable, Identifiable {
    let id: String
    let kind: String
    let name: String
    let one_line: String
    let path: String
    let why: String
    let score: Double
}

struct BriefFailureHint: Codable, Identifiable {
    let run_id: String
    let worker: String
    let error: String

    var id: String { run_id }
}

struct BriefResponse: Codable {
    let task: String
    let abstained: Bool
    let hits: [BriefHit]
    let reranked: Bool
    let past_failures: [BriefFailureHint]
}

// MARK: - Context Check & Cold Archive (GET /api/check, POST /api/check/archive, POST /api/check/restore)

struct AlwaysLoadedFile: Codable, Identifiable {
    let name: String
    let path: String
    let bytes: Int
    let est_tokens: Int
    let scope: String
    let bloated: Bool

    var id: String { path }
}

struct SkillUsageStat: Codable, Identifiable {
    let id: String
    let name: String
    let kind: String
    let source_kind: String
    let skill_path: String
    let est_tokens: Int
    let bytes: Int
    let suggested_count: Int
    let read_count: Int
    let last_used_at: Double?
    let days_since_use: UInt64?
    let status: String
}

struct CheckFinding: Codable, Identifiable {
    let kind: String
    let severity: String
    let name: String
    let path: String
    let bytes: Int
    let est_tokens: Int
    let days_unused: UInt64?
    let reason: String
    let suggested_action: String

    var id: String { "\(kind)::\(name)::\(path)" }
}

struct ArchivedSkillRecord: Codable, Identifiable {
    let id: String
    let name: String
    let original_path: String
    let archive_path: String
    let archived_at: String
    let sha256: String
    let est_tokens: Int
    let bytes: Int
}

struct CheckSummary: Codable {
    let always_loaded_bytes: Int
    let always_loaded_tokens: Int
    let active_skills_count: Int
    let cold_archive_count: Int
    let stale_count: Int
    let oversized_count: Int
    let duplicate_count: Int
    let reclaimable_bytes: Int
    let reclaimable_tokens: Int
}

struct CheckReport: Codable {
    let scanned_path: String
    let generated_at: String
    let summary: CheckSummary
    let always_loaded_files: [AlwaysLoadedFile]
    let findings: [CheckFinding]
    let skill_stats: [SkillUsageStat]
    let archived: [ArchivedSkillRecord]
    let suggested_commands: [String]
    let brief: BriefResponse?
}

struct ArchiveApplyResult: Codable {
    let ok: Bool
    let archived: [ArchivedSkillRecord]
    let skipped: [String]
    let report: CheckReport
}

struct RestoreSkillResult: Codable {
    let ok: Bool
    let restored: ArchivedSkillRecord
    let report: CheckReport
}




// MARK: - Adoption (GET /api/adoption?days=7)

struct AdoptionClient: Codable, Identifiable, Equatable {
    let client: String
    let calls: Int
    let tools: [String: Int]
    let last_call: String?
    var id: String { client }

    /// "lb_brief 4, lb_run 2" — most used first, ties alphabetical.
    var toolsSummary: String {
        tools.sorted { $0.value != $1.value ? $0.value > $1.value : $0.key < $1.key }
            .map { "\($0.key.isEmpty ? "?" : $0.key) \($0.value)" }
            .joined(separator: ", ")
    }
}

struct AdoptionResponse: Codable, Equatable {
    let days: Int
    let clients: [AdoptionClient]

    /// Most calls first; stable by name.
    var sortedClients: [AdoptionClient] {
        clients.sorted { $0.calls != $1.calls ? $0.calls > $1.calls : $0.client < $1.client }
    }
}

// MARK: - Sessions filtering

enum SessionFiltering {
    /// Real-only mode keeps sessions whose id the daemon listed in `/api/runs?real=1`.
    /// `realIDs == nil` (not loaded yet / fetch failed) shows everything rather than hiding work.
    static func visible(_ sessions: [SessionRow], realIDs: Set<String>?, showTests: Bool) -> [SessionRow] {
        guard !showTests, let realIDs else { return sessions }
        return sessions.filter { realIDs.contains($0.id) }
    }
}
