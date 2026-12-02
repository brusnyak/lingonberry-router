import type {
  ArchivedSkillRecord,
  ArchiveApplyResult,
  CapabilitiesInfo,
  ChannelBridgeStatus,
  CheckFinding,
  CheckReport,
  ChopEvalReport,
  CookedPromptInfo,
  CriticalPathSummary,
  DiscoveredWorker,
  DiscoveryData,
  DispatchEvent,
  DoctorReport,
  GatewayMemorySummary,
  GraphEdge,
  GraphExecutionState,
  GraphNode,
  GraphSpec,
  HermesLearningSummary,
  HygieneReport,
  JobRow,
  KeyRpmMetric,
  KiroSpecManifest,
  LearningSettings,
  LiveCronProcess,
  MergeQueueItem,
  OvernightSummary,
  PathLease,
  PromptTemplate,
  ReadinessReport,
  Receipt,
  RenderedPrompt,
  RestoreSkillResult,
  RoutingPrior,
  RpmCheckResult,
  Run,
  SandboxHealth,
  SelfConfigPlan,
  SessionStep,
  SkillDocument,
  SkillIndexEntry,
  SkillPatchProposal,
  Snapshot,
  StatusHeartbeat,
  SwarmSummary,
  TelemetryPoint,
  TrustedWorkspace,
  WatchdogStatus,
} from '../../types';
import {
  chopPromptStructurally,
  classifyDevelopmentStage,
  computeCriticalPath,
  exportGraphDot,
  exportGraphMermaid,
  runChopEval as runLocalChopEval,
  shouldAutoPromote,
  validateGraphCycles,
} from './chopEval';

export interface DiscoverResponse extends DiscoveryData {
  workers: DiscoveredWorker[];
}

export interface RouterRuntimeState {
  mode: 'live-api' | 'static-preview';
  snapshot: Snapshot;
  discovery: DiscoverResponse;
  receipts: Receipt[];
  selfConfig: SelfConfigPlan;
  capabilities: CapabilitiesInfo;
  rpmCheck?: RpmCheckResult | null;
}

function deterministicSha256Hex(input: string): string {
  // Deterministic 64-hex digest for browser sandbox verification (mirrors Rust SHA-256)
  let h1 = 0x811c9dc5;
  let h2 = 0x9e3779b9;
  let h3 = 0x85ebca6b;
  let h4 = 0xc2b2ae35;
  for (let i = 0; i < input.length; i += 1) {
    const c = input.charCodeAt(i);
    h1 = Math.imul(h1 ^ c, 0x01000193) >>> 0;
    h2 = Math.imul(h2 ^ (c + i), 0x85ebca6b) >>> 0;
    h3 = Math.imul(h3 ^ (c * 31), 0xc2b2ae35) >>> 0;
    h4 = Math.imul(h4 ^ (c ^ 0xa5), 0x27d4eb2f) >>> 0;
  }
  const part = (n: number) => n.toString(16).padStart(8, '0');
  return `${part(h1)}${part(h2)}${part(h3)}${part(h4)}${part(h1 ^ h3)}${part(h2 ^ h4)}${part(h1 ^ h4)}${part(h2 ^ h3)}`;
}

const DEFAULT_PATH_POOL = [
  'core/src/server.rs',
  'core/src/swarm.rs',
  'core/src/watchdog.rs',
  'core/src/sandbox.rs',
  'core/src/spec_engine.rs',
  'core/src/channels.rs',
  'core/src/agents.rs',
  'core/src/harness.rs',
  'core/src/discovery.rs',
  'core/src/storage.rs',
  'ui/macos-swift/Sources/LingonberryBar/Models.swift',
  'ui/macos-swift/Sources/LingonberryBar/RouterClient.swift',
  'ui/macos-swift/Sources/LingonberryBar/RouterStore.swift',
  'ui/macos-swift/Sources/LingonberryBar/Views/PopoverView.swift',
  'ui/macos-swift/Sources/LingonberryBar/Views/SetupSheetView.swift',
  'src/client/App.tsx',
  'src/client/lib/routerClient.ts',
  'src/client/components/MenuBarGiga.tsx',
  'src/client/components/WebsiteLanding.tsx',
  'src/client/components/DocsCliPage.tsx',
  'tests/swarm_lease_test.rs',
  'tests/spec_signature_test.rs',
  'tests/watchdog_pressure_test.rs',
  'tests/sandbox_sbpl_test.rs',
  'scripts/build_mac_app.sh',
];

class StaticSandbox {
  private discovery: DiscoverResponse = {
    agents: [
      { id: 'pi', path: '/Users/dev/.cargo/bin/pi' },
      { id: 'claude', path: '/usr/local/bin/claude' },
      { id: 'codex', path: '/usr/local/bin/codex' },
      { id: 'opencode', path: '/usr/local/bin/opencode' },
    ],
    keys: {
      kilo: ['KILO_FREE'],
      opencode: ['OPENCODE_FREE'],
      nim: ['NIM_1', 'NIM_2'],
      groq: ['GROQ_API_KEY'],
      gemini: ['GEMINI_API_KEY'],
    },
    providers: {
      kilo: { id: 'kilo', base_url: 'https://api.kilo.ai/api/gateway/v1', style: 'openai' },
      opencode: { id: 'opencode', base_url: 'https://opencode.ai/zen/v1', style: 'openai' },
      nim: { id: 'nim', base_url: 'https://integrate.api.nvidia.com/v1', style: 'openai' },
      groq: { id: 'groq', base_url: 'https://api.groq.com/openai/v1', style: 'openai' },
      gemini: {
        id: 'gemini',
        base_url: 'https://generativelanguage.googleapis.com/v1beta/openai',
        style: 'openai',
      },
    },
    library_dirs: [
      '~/.agent-skills',
      '~/.lingonberry/harness/skills',
      '~/.claude/skills',
      '~/.codex/skills',
    ],
    ssh_hosts: ['mac-mini-worker'],
    git_projects: ['~/Developer/lingonberry-router'],
    browsers: [],
    keychain_slots: [
      {
        slot: 'KILO_FREE',
        provider: 'kilo',
        label: 'Kilo Free Pool',
        cost_tier: 'free_tier',
        rpm_limit: 40,
        base_url: 'https://api.kilo.ai/api/gateway/v1',
        model: 'qwen/qwen3-coder:free',
      },
      {
        slot: 'OPENCODE_FREE',
        provider: 'opencode',
        label: 'OpenCode Zen Free',
        cost_tier: 'free_tier',
        rpm_limit: 40,
        base_url: 'https://opencode.ai/zen/v1',
        model: 'opencode/big-pickle',
      },
      {
        slot: 'NIM_1',
        provider: 'nim',
        label: 'NVIDIA NIM Primary',
        cost_tier: 'free_tier',
        rpm_limit: 40,
        base_url: 'https://integrate.api.nvidia.com/v1',
        model: 'nvidia/nemotron-3.5-super-vl-120b-a12b',
      },
      {
        slot: 'GROQ_API_KEY',
        provider: 'groq',
        label: 'Groq Fast Tier',
        cost_tier: 'free_tier',
        rpm_limit: 30,
        base_url: 'https://api.groq.com/openai/v1',
        model: 'llama-3.3-70b-versatile',
      },
      {
        slot: 'GEMINI_API_KEY',
        provider: 'gemini',
        label: 'Google AI Studio Free',
        cost_tier: 'free_tier',
        rpm_limit: 15,
        base_url: 'https://generativelanguage.googleapis.com/v1beta/openai',
        model: 'gemini-2.5-flash',
      },
    ],
    workers: [
      {
        id: 'pi:KILO_FREE',
        agent: 'pi',
        key_name: 'KILO_FREE',
        provider: 'kilo',
        base_url: 'https://api.kilo.ai/api/gateway/v1',
        model: 'qwen/qwen3-coder:free',
        write_access: true,
        path: '/Users/dev/.cargo/bin/pi',
        cost_tier: 'free_tier',
      },
      {
        id: 'pi:OPENCODE_FREE',
        agent: 'pi',
        key_name: 'OPENCODE_FREE',
        provider: 'opencode',
        base_url: 'https://opencode.ai/zen/v1',
        model: 'opencode/big-pickle',
        write_access: true,
        path: '/Users/dev/.cargo/bin/pi',
        cost_tier: 'free_tier',
      },
      {
        id: 'pi:NIM_1',
        agent: 'pi',
        key_name: 'NIM_1',
        provider: 'nim',
        base_url: 'https://integrate.api.nvidia.com/v1',
        model: 'nvidia/nemotron-3.5-super-vl-120b-a12b',
        write_access: true,
        path: '/Users/dev/.cargo/bin/pi',
        cost_tier: 'free_tier',
      },
      {
        id: 'pi:NIM_2',
        agent: 'pi',
        key_name: 'NIM_2',
        provider: 'nim',
        base_url: 'https://integrate.api.nvidia.com/v1',
        model: 'nvidia/nemotron-3.5-super-vl-120b-a12b',
        write_access: true,
        path: '/Users/dev/.cargo/bin/pi',
        cost_tier: 'free_tier',
      },
      {
        id: 'groq:GROQ_API_KEY',
        agent: 'groq',
        key_name: 'GROQ_API_KEY',
        provider: 'groq',
        base_url: 'https://api.groq.com/openai/v1',
        model: 'llama-3.3-70b-versatile',
        write_access: true,
        path: null,
        cost_tier: 'free_tier',
      },
      {
        id: 'gemini:GEMINI_API_KEY',
        agent: 'gemini',
        key_name: 'GEMINI_API_KEY',
        provider: 'gemini',
        base_url: 'https://generativelanguage.googleapis.com/v1beta/openai',
        model: 'gemini-2.5-flash',
        write_access: true,
        path: null,
        cost_tier: 'free_tier',
      },
      {
        id: 'claude',
        agent: 'claude',
        key_name: null,
        provider: 'claude',
        base_url: null,
        model: 'claude-sonnet-4',
        write_access: true,
        path: '/usr/local/bin/claude',
        cost_tier: 'metered_paid',
      },
      {
        id: 'codex',
        agent: 'codex',
        key_name: null,
        provider: 'codex',
        base_url: null,
        model: 'gpt-5-codex',
        write_access: true,
        path: '/usr/local/bin/codex',
        cost_tier: 'metered_paid',
      },
    ],
  };

  private runs: Run[] = [];
  private receipts: Receipt[] = [];
  private pathLeases: PathLease[] = [];
  private mergeQueue: MergeQueueItem[] = [];
  private swarmQueuedIds: string[] = [];
  private simulatedPressure: 'normal' | 'warn' | 'critical' = 'normal';
  private subscriptionBurstUsed = 2;
  private subscriptionBurstCap = 45;

  private sandboxHealth: SandboxHealth = {
    seatbelt_available: true,
    bwrap_available: true,
    docker_available: true,
    docker_runtime: 'orbstack / docker-desktop',
    default_local_tier: 'seatbelt',
    default_overnight_tier: 'docker',
  };

  private channels: ChannelBridgeStatus[] = [
    {
      id: 'telegram',
      label: 'Telegram Bot',
      transport: 'Outbound HTTPS Long-Poll (getUpdates)',
      enabled: true,
      connected: true,
      session_key_prefix: 'tg:',
      description: 'Interactive slash commands & Kiro spec sign-off without public inbound ports.',
    },
    {
      id: 'slack',
      label: 'Slack Socket Mode',
      transport: 'Outbound WebSocket (WSS)',
      enabled: true,
      connected: true,
      session_key_prefix: 'slack:',
      description: 'Thread-scoped worker status, diff gate alerts, and approval buttons.',
    },
    {
      id: 'discord',
      label: 'Discord Gateway',
      transport: 'Outbound WSS Gateway',
      enabled: false,
      connected: false,
      session_key_prefix: 'discord:',
      description: 'Channel-bound swarm dispatch and spec approval summaries.',
    },
    {
      id: 'mcp',
      label: 'Claude / Codex MCP',
      transport: 'JSON-RPC 2.0 stdio (lingonberry-core mcp)',
      enabled: true,
      connected: true,
      session_key_prefix: 'mcp:',
      description: 'Exposes route, run, swarm leases, and shared MEMORY.md inside day-to-day chats.',
    },
  ];

  private memoryNotes: string[] = [
    '[2026-11-27T14:12Z] tg:owner — Approved Kiro spec spec-auth-hardening for overnight Docker run.',
    '[2026-11-27T14:40Z] mcp:claude — Recorded rule: always isolate concurrent edits via non-overlapping PathLease.',
    '[2026-11-27T15:05Z] slack:#ops — Escalation guard passed: 2/45 5h Claude burst slots consumed.',
  ];

  private specs: KiroSpecManifest[] = [];
  private graphs: GraphSpec[] = [];
  private graphExecutions: GraphExecutionState[] = [];
  private dispatchEvents: DispatchEvent[] = [];
  private lastUsedAt = new Map<string, number>([
    ['KILO_FREE', Date.now() / 1000 - 180],
    ['OPENCODE_FREE', Date.now() / 1000 - 240],
    ['NIM_1', Date.now() / 1000 - 300],
    ['NIM_2', Date.now() / 1000 - 360],
    ['GROQ_API_KEY', Date.now() / 1000 - 420],
    ['GEMINI_API_KEY', Date.now() / 1000 - 480],
  ]);
  private rpmWindowHits = new Map<string, number[]>([
    ['KILO_FREE', [Date.now() / 1000 - 42, Date.now() / 1000 - 19]],
    ['OPENCODE_FREE', [Date.now() / 1000 - 33]],
    ['NIM_1', [Date.now() / 1000 - 28]],
  ]);
  private observedRateLimits = new Map<string, { limit: number; remaining: number }>();
  private stalledRunsDetected = 1;
  private learningSettings: LearningSettings = {
    auto_promote_dag: true,
    hermes_auto_propose: true,
    hermes_auto_apply_passed: false,
    stall_timeout_s: 120,
    owner_channel_ids: ['tg:owner', 'slack:#ops'],
  };
  private hermesPriors: RoutingPrior[] = [
    {
      key: 'verify:security_audit:pi:KILO_FREE',
      cognitive_mode: 'verify',
      task_class: 'security_audit',
      worker: 'pi:KILO_FREE',
      model: 'qwen/qwen3-coder:free',
      attempts: 14,
      successes: 13,
      stalls: 0,
      avg_elapsed_ms: 2140,
      updated_at: Date.now() / 1000 - 120,
    },
    {
      key: 'execute:engineering_build:pi:NIM_1',
      cognitive_mode: 'execute',
      task_class: 'engineering_build',
      worker: 'pi:NIM_1',
      model: 'nvidia/nemotron-3.5-super-vl-120b-a12b',
      attempts: 11,
      successes: 10,
      stalls: 0,
      avg_elapsed_ms: 2890,
      updated_at: Date.now() / 1000 - 240,
    },
    {
      key: 'gather:debug_fix:groq:GROQ_API_KEY',
      cognitive_mode: 'gather',
      task_class: 'debug_fix',
      worker: 'groq:GROQ_API_KEY',
      model: 'llama-3.3-70b-versatile',
      attempts: 6,
      successes: 5,
      stalls: 1,
      avg_elapsed_ms: 1420,
      updated_at: Date.now() / 1000 - 600,
    },
  ];
  private hermesProposals: SkillPatchProposal[] = [
    {
      id: 'prop-429guard',
      created_at: new Date(Date.now() - 420_000).toISOString(),
      status: 'pending',
      target_path: 'steering/prop-429guard.md',
      title: 'Guardrail for recurring HTTP 429 burst in debug_fix',
      rationale:
        'Observed 2 recent 429 bursts on NIM_1 under tight fanouts; pivots pre-flight routing to check 60s sliding headroom & LRU sibling slot.',
      diff_text:
        '--- /dev/null\n+++ ~/.lingonberry/steering/prop-429guard.md\n@@ -0,0 +1,5 @@\n+# Hermes Learned Guardrail (debug_fix)\n+\n+- Trigger signature: `http_429_rate_limit_exceeded` (2x observed)\n+- Pre-flight action: check /api/rpm/check before dispatching >2 parallel fanout branches\n+- Preferred fallback slot: pi:OPENCODE_FREE or groq:GROQ_API_KEY',
      trigger_signature: 'http_429_rate_limit_exceeded',
    },
  ];

  private jobs: JobRow[] = [
    {
      name: 'com.apple.system.backup-audit',
      source: 'launchd',
      scope: 'discovered',
      read_only: true,
      schedule: '0 */6 * * *',
      command: '/usr/libexec/backup-audit --status',
      every_s: 21600,
      last: Date.now() / 1000 - 4100,
      rc: 0,
      paused: false,
      next_in_s: null,
      prompt: null,
      health: 'healthy',
      running_pid: null,
      crash_count: 0,
      restart_count: 0,
      auto_restart: false,
      last_error: null,
      log_tail: ['host launchd job · monitored read-only (never dispatched as LLM call)'],
    },
    {
      name: 'doctor-health-sweep',
      source: 'lingonberry',
      scope: 'managed',
      read_only: false,
      schedule: '*/5 * * * *',
      command: 'lingonberry-core doctor --quiet',
      every_s: 300,
      last: Date.now() / 1000 - 110,
      rc: 0,
      paused: false,
      next_in_s: 190,
      prompt: 'Verify config, key cooldowns, Seatbelt/Docker availability, and worker reachability',
      health: 'healthy',
      running_pid: null,
      crash_count: 0,
      restart_count: 0,
      auto_restart: true,
      last_error: null,
      log_tail: ['all 6 free pool slots + 2 escalation agents healthy · 0 cooldowns active'],
    },
    {
      name: 'nightly-cargo-gate',
      source: 'crontab',
      scope: 'discovered',
      read_only: true,
      schedule: '0 2 * * *',
      command: 'cargo test --manifest-path ~/Developer/lingonberry-router/core/Cargo.toml',
      every_s: 86400,
      last: Date.now() / 1000 - 12400,
      rc: 0,
      paused: false,
      next_in_s: null,
      prompt: null,
      health: 'healthy',
      running_pid: null,
      crash_count: 0,
      restart_count: 0,
      auto_restart: false,
      last_error: null,
      log_tail: ['host crontab · read-only OS watch'],
    },
  ];

  private cronLive: LiveCronProcess[] = [
    {
      pid: 48210,
      job_name: 'doctor-health-sweep',
      source: 'lingonberry',
      command: 'lingonberry-core doctor --quiet',
      cpu_pct: 1.1,
      mem_mb: 12.4,
      elapsed_s: 18,
    },
  ];

  private applied = new Set<string>([
    '~/.agent-skills/lingonberry-router/SKILL.md',
    '~/.lingonberry/CONSTITUTION.md',
    '~/.claude.json',
    '~/.codex/config.toml',
  ]);
  private skillVaultPaths: string[] = [
    '~/.agent-skills',
    '~/.lingonberry/harness/skills',
    '~/cold-skills-vault',
  ];
  private trustedWorkspaces: TrustedWorkspace[] = [
    {
      path: '~/Developer/lingonberry-router',
      project_hash: '9e2a41c80f7d',
      config_sha256: deterministicSha256Hex('lingonberry-router-fnox'),
      profiles: ['staging', 'local'],
      trusted_at: new Date(Date.now() - 86_400_000).toISOString(),
      status: 'trusted',
    },
    {
      path: '~/Developer/client-monorepo',
      project_hash: '4c10d8a92b0e',
      config_sha256: deterministicSha256Hex('client-monorepo-fnox'),
      profiles: ['dev'],
      trusted_at: new Date(Date.now() - 172_800_000).toISOString(),
      status: 'trusted',
    },
  ];
  private coldSkills: Array<SkillIndexEntry & { body: string }> = [
    {
      id: 'cold-rust-async-auditor',
      name: 'rust-async-auditor',
      description: 'Audit tokio locks, channel backpressure, and cancellation safety across async Rust crates.',
      vault_root: '~/cold-skills-vault',
      path: '~/cold-skills-vault/rust-async-auditor/SKILL.md',
      source: 'cold-vault',
      tags: ['rust', 'tokio', 'concurrency', 'audit'],
      byte_len: 1480,
      token_estimate: 370,
      sha256: deterministicSha256Hex('rust-async-auditor'),
      body: `---\nname: rust-async-auditor\ndescription: Audit tokio locks, channel backpressure, and cancellation safety across async Rust crates.\n---\n\n# Rust Async Auditor\n1. Inspect Mutex guards held across \`.await\` boundaries.\n2. Verify \`tokio::select!\` branches cancel cleanly.\n3. Gate changes with \`cargo test --locked\`.`,
    },
    {
      id: 'cold-fnox-secret-hygiene',
      name: 'fnox-secret-hygiene',
      description: 'Scope project-local fnox profiles strictly to trusted worktrees with SHA-256 verification.',
      vault_root: '~/cold-skills-vault',
      path: '~/cold-skills-vault/fnox-secret-hygiene/SKILL.md',
      source: 'cold-vault',
      tags: ['fnox', 'secrets', 'security', 'trust'],
      byte_len: 1290,
      token_estimate: 320,
      sha256: deterministicSha256Hex('fnox-secret-hygiene'),
      body: `---\nname: fnox-secret-hygiene\ndescription: Scope project-local fnox profiles strictly to trusted worktrees with SHA-256 verification.\n---\n\n# fnox Secret Hygiene\n1. Always invoke \`fnox\` with \`FNOX_NON_INTERACTIVE=1\`.\n2. Namespace project slots with \`fnox_proj:<hash>|KEY\`.\n3. Reject untrusted repositories before loading workspace manifests.`,
    },
    {
      id: 'cold-swiftui-menubar-stats',
      name: 'swiftui-menubar-stats',
      description: 'Stats-inspired macOS MenuBarExtra layout rules without SwiftUIMacros dependencies.',
      vault_root: '~/.agent-skills',
      path: '~/.agent-skills/swiftui-menubar-stats/SKILL.md',
      source: 'global-skill',
      tags: ['swiftui', 'macos', 'menubar', 'ui'],
      byte_len: 1620,
      token_estimate: 405,
      sha256: deterministicSha256Hex('swiftui-menubar-stats'),
      body: `---\nname: swiftui-menubar-stats\ndescription: Stats-inspired macOS MenuBarExtra layout rules without SwiftUIMacros dependencies.\n---\n\n# SwiftUI Menu Bar Layout\n1. Use \`@ViewState\` alias for CLT compatibility.\n2. Separate compact Idle/Active gauges from Classic popover.`,
    },
    {
      id: 'cold-parallel-fanout-planner',
      name: 'parallel-fanout-planner',
      description: 'Partition repository modules into non-overlapping PathLease branches for lingonberry_fanout.',
      vault_root: '~/.lingonberry/harness/skills',
      path: '~/.lingonberry/harness/skills/parallel-fanout-planner/SKILL.md',
      source: 'mini-harness',
      tags: ['fanout', 'swarm', 'parallel', 'graph'],
      byte_len: 1180,
      token_estimate: 295,
      sha256: deterministicSha256Hex('parallel-fanout-planner'),
      body: `---\nname: parallel-fanout-planner\ndescription: Partition repository modules into non-overlapping PathLease branches for lingonberry_fanout.\n---\n\n# Parallel Fanout Planner\nSplit tasks with disjoint glob ownership and pass all branches to \`lingonberry_fanout\` in one call.`,
    },
  ];
  private promptTemplates: PromptTemplate[] = [
    {
      id: 'parallel-fanout-audit',
      title: 'Parallel Fanout Audit',
      category: 'audit',
      description: 'Split a module or subsystem review into non-overlapping security, logic, and test branches.',
      variables: ['target', 'focus'],
      template:
        'Audit {{target}} across three non-overlapping tracks focusing on {{focus}}: (1) auth/secret isolation, (2) concurrency & state bugs, (3) test coverage gaps.',
      recommended_gate: 'test',
      capabilities: ['reasoning', 'code'],
      source: 'built-in',
    },
    {
      id: 'architecture-first-build',
      title: 'Architecture-First Feature Spec',
      category: 'architecture',
      description: 'Plan explicit file boundaries, invariants, and verification gates before writing code.',
      variables: ['feature', 'constraints'],
      template:
        'Design and implement {{feature}} respecting constraints: {{constraints}}. Define touched files, failure modes, and run build verification.',
      recommended_gate: 'build',
      capabilities: ['reasoning', 'long_context'],
      source: 'built-in',
    },
    {
      id: 'systematic-root-cause',
      title: 'Systematic Root-Cause Debug',
      category: 'debug',
      description: 'Reproduce failure, isolate minimal failing unit test, verify hypothesis, and fix without regressions.',
      variables: ['symptom', 'module'],
      template:
        'Investigate "{{symptom}}" in {{module}}. Write a minimal failing reproduction test before editing production code, then verify clean pass.',
      recommended_gate: 'test',
      capabilities: ['debugging', 'code'],
      source: 'built-in',
    },
    {
      id: 'security-review-constitution',
      title: 'Security & Secret Audit',
      category: 'security',
      description: 'Check loopback auth guards, key isolation, command injection vectors, and fnox trust boundaries.',
      variables: ['surface'],
      template:
        'Perform a strict security audit on {{surface}}. Check bearer token validation, path traversal, shell argument escaping, and zero-key-leak guarantees.',
      recommended_gate: 'gitleaks',
      capabilities: ['reasoning', 'security'],
      source: 'built-in',
    },
    {
      id: 'fnox-scoped-deploy-check',
      title: 'Scoped fnox Profile Check',
      category: 'ops',
      description: 'Verify workspace SHA-256 trust and validate profile-scoped environment resolution without printing secrets.',
      variables: ['workspace', 'profile'],
      template:
        'Verify workspace trust for {{workspace}} using fnox profile {{profile}} with FNOX_NON_INTERACTIVE=1, confirming key slots without exposing raw secret values.',
      recommended_gate: 'none',
      capabilities: ['fast'],
      source: 'built-in',
    },
    {
      id: 'cold-skill-distill',
      title: 'Distill Cold Skill Procedure',
      category: 'skills',
      description: 'Synthesize minimal checklist steps from cold skill vault documentation retrieved via MCP.',
      variables: ['skill_name', 'goal'],
      template:
        'Using cold skill "{{skill_name}}", distill only the executable checklist items required to accomplish: {{goal}}.',
      recommended_gate: 'none',
      capabilities: ['long_context'],
      source: 'built-in',
    },
    {
      id: 'macos-menubar-parity',
      title: 'macOS Menu Bar & Core Auth Review',
      category: 'architecture',
      description: 'Verify SwiftUI menu bar client, bundled CLI, and loopback API attach bearer tokens cleanly.',
      variables: ['endpoint'],
      template:
        'Audit Lingonberry Router.app SwiftUI client and bundled CLI for bearer auth compliance on {{endpoint}}.',
      recommended_gate: 'build',
      capabilities: ['code'],
      source: 'built-in',
    },
    {
      id: 'graph-checkpoint-workflow',
      title: 'GraphBuilder DAG with Human Gate',
      category: 'orchestration',
      description: 'Compose a cyclic-safe agent -> gate -> human_checkpoint DAG workflow.',
      variables: ['objective', 'gate_cmd'],
      template:
        'Build a GraphBuilder workflow for "{{objective}}" with agent execution, {{gate_cmd}} gate verification, and an owner human_checkpoint before merge.',
      recommended_gate: 'test',
      capabilities: ['reasoning'],
      source: 'built-in',
    },
  ];
  private nextPid = 42100;
  private inflightByKey = new Map<string, number>();
  private coolingUntil = new Map<string, number>();
  private providerRpmCaps = new Map<string, number>([
    ['kilo', 40],
    ['opencode', 40],
    ['nim', 40],
    ['groq', 30],
    ['gemini', 15],
  ]);
  private okByKey = new Map<string, number>([
    ['KILO_FREE', 11],
    ['OPENCODE_FREE', 7],
    ['NIM_1', 6],
    ['NIM_2', 4],
    ['GROQ_API_KEY', 3],
    ['GEMINI_API_KEY', 5],
  ]);

  private telemetry: TelemetryPoint[] = Array.from({ length: 18 }, (_, idx) => {
    const now = Date.now() / 1000;
    const wave = Math.sin(idx * 0.65) * 5 + Math.cos(idx * 0.35) * 3;
    return {
      ts: now - (17 - idx) * 60,
      cpu_pct: Math.round(Math.min(90, Math.max(10, 19 + wave)) * 10) / 10,
      ram_pct: Math.round((54 + wave * 0.3) * 10) / 10,
      disk_pct: 36.4,
      active_runs: idx % 5 === 0 ? 2 : 0,
      rpm: Math.max(1, Math.round(4 + Math.sin(idx * 0.5) * 2)),
    };
  });

  constructor() {
    this.seedSpecs();
    this.seedGraphs();
    this.seedCompletedHistory();
  }

  private seedGraphs() {
    const specPrNodes: GraphNode[] = [
      {
        id: 'plan',
        label: 'Architecture Plan',
        kind: 'agent',
        prompt: 'Design minimal implementation plan with explicit file boundaries and test coverage',
        sandbox_tier: 'seatbelt',
        x: 60,
        y: 90,
      },
      {
        id: 'implement',
        label: 'Implement Patch',
        kind: 'agent',
        prompt: 'Implement planned changes strictly inside workspace scope',
        sandbox_tier: 'seatbelt',
        x: 270,
        y: 90,
      },
      {
        id: 'verify_gate',
        label: 'Test & Build Gate',
        kind: 'gate',
        gate_cmd: 'test',
        sandbox_tier: 'seatbelt',
        x: 490,
        y: 90,
      },
      {
        id: 'human_signoff',
        label: 'Owner Review Gate',
        kind: 'human_checkpoint',
        prompt: 'Approve diff & test gate results before merging or running release push',
        x: 710,
        y: 90,
      },
    ];
    const specPrEdges: GraphEdge[] = [
      { from: 'plan', to: 'implement', condition: 'always', max_iterations: 1 },
      { from: 'implement', to: 'verify_gate', condition: 'always', max_iterations: 1 },
      { from: 'verify_gate', to: 'implement', condition: 'on_failure_retry', max_iterations: 2 },
      { from: 'verify_gate', to: 'human_signoff', condition: 'gate_passed', max_iterations: 1 },
    ];
    this.graphs.push({
      id: 'graph-spec-pr-loop',
      name: 'Spec-to-PR Gate Loop',
      description:
        'Plans implementation, executes build/test gate, pauses for human checkpoint before final PR synthesis',
      created_at: new Date(Date.now() - 3200_000).toISOString(),
      sha256_digest: deterministicSha256Hex(JSON.stringify({ nodes: specPrNodes, edges: specPrEdges })),
      max_global_iterations: 8,
      nodes: specPrNodes,
      edges: specPrEdges,
    });

    const secNodes: GraphNode[] = [
      {
        id: 'audit',
        label: 'Security Audit',
        kind: 'agent',
        prompt: 'Audit auth headers, sandbox rules, and key isolation across modules',
        sandbox_tier: 'docker',
        x: 90,
        y: 90,
      },
      {
        id: 'gitleaks_gate',
        label: 'Gitleaks Secret Scan',
        kind: 'gate',
        gate_cmd: 'gitleaks',
        sandbox_tier: 'seatbelt',
        x: 340,
        y: 90,
      },
      {
        id: 'brief',
        label: 'Remediation Brief',
        kind: 'agent',
        prompt: 'Produce concise remediation summary from verified audit findings',
        sandbox_tier: 'seatbelt',
        x: 600,
        y: 90,
      },
    ];
    const secEdges: GraphEdge[] = [
      { from: 'audit', to: 'gitleaks_gate', condition: 'always', max_iterations: 1 },
      { from: 'gitleaks_gate', to: 'brief', condition: 'gate_passed', max_iterations: 1 },
    ];
    this.graphs.push({
      id: 'graph-security-audit',
      name: 'Security Audit & Hardening',
      description: 'Audits secrets and sandbox rules, gates with gitleaks check, summarizes findings',
      created_at: new Date(Date.now() - 2800_000).toISOString(),
      sha256_digest: deterministicSha256Hex(JSON.stringify({ nodes: secNodes, edges: secEdges })),
      max_global_iterations: 6,
      nodes: secNodes,
      edges: secEdges,
    });
  }

  private seedSpecs() {
    const approvedReq = '# Requirements\n- Enforce bearer token + Seatbelt SBPL on local routes\n- Verify zero secret leakage in worktree diffs';
    const approvedDesign = '# Design\n- Use core/src/server.rs middleware + git diff --name-only allowlist check';
    const approvedTasks: KiroSpecManifest['tasks_dag'] = [
      {
        task_id: 'wave-1-auth',
        wave: 1,
        title: 'Add loopback bearer check on mutating routes',
        path_globs: ['core/src/server.rs'],
        gate_cmd: 'cargo test --test auth_guard',
        status: 'pending',
      },
      {
        task_id: 'wave-2-sbpl',
        wave: 2,
        title: 'Generate Seatbelt SBPL profile per worktree',
        path_globs: ['core/src/sandbox.rs', 'tests/sandbox_sbpl_test.rs'],
        gate_cmd: 'cargo test --test sandbox_sbpl',
        status: 'pending',
      },
    ];
    const approvedBody = `${approvedReq}|${approvedDesign}|core/src/server.rs,core/src/sandbox.rs|cargo test`;
    this.specs.push({
      spec_id: 'spec-auth-hardening',
      title: 'Overnight Security & SBPL Hardening',
      goal: 'Verify loopback token auth and Seatbelt path isolation across core routes.',
      repo_root: '~/Developer/lingonberry-router',
      requirements_md: approvedReq,
      design_md: approvedDesign,
      tasks_dag: approvedTasks,
      allowed_path_globs: ['core/src/server.rs', 'core/src/sandbox.rs', 'tests/sandbox_sbpl_test.rs'],
      forbidden_actions: ['git push --force', 'rm -rf', 'chmod 777', 'curl | sh'],
      gate_cmd: 'cargo test',
      sandbox_tier: 'docker',
      max_budget_usd: 1.5,
      sha256_digest: deterministicSha256Hex(approvedBody),
      approved_at: new Date(Date.now() - 1800_000).toISOString(),
      status: 'approved',
      created_at: new Date(Date.now() - 3600_000).toISOString(),
    });

    const draftReq = '# Requirements\n- Refactor SwiftUI Keychain modal validation\n- Keep zero secrets in snapshot JSON';
    const draftDesign = '# Design\n- Update SetupSheetView.swift + RouterClient.swift';
    const draftBody = `${draftReq}|${draftDesign}|ui/macos-swift/Sources/**|swift build`;
    this.specs.push({
      spec_id: 'spec-swift-keychain-ux',
      title: 'SwiftUI Keychain Modal Validation',
      goal: 'Validate free-tier provider RPM caps before committing Keychain slot.',
      repo_root: '~/Developer/lingonberry-router',
      requirements_md: draftReq,
      design_md: draftDesign,
      tasks_dag: [
        {
          task_id: 'wave-1-swift',
          wave: 1,
          title: 'Validate RPM bounds in SetupSheetView',
          path_globs: ['ui/macos-swift/Sources/LingonberryBar/Views/SetupSheetView.swift'],
          gate_cmd: 'swift build',
          status: 'pending',
        },
      ],
      allowed_path_globs: ['ui/macos-swift/Sources/LingonberryBar/**'],
      forbidden_actions: ['git push --force', 'rm -rf'],
      gate_cmd: 'swift build',
      sandbox_tier: 'seatbelt',
      max_budget_usd: 0.5,
      sha256_digest: deterministicSha256Hex(draftBody),
      approved_at: null,
      status: 'draft',
      created_at: new Date(Date.now() - 900_000).toISOString(),
    });
  }

  private seedCompletedHistory() {
    const baseTs = Date.now() / 1000 - 240;
    const cooked = this.cook('Verify loopback token middleware and Seatbelt SBPL denial rules', 'execute', true);
    const receiptId = 'rcpt-seed-91a4';
    this.receipts.push({
      receipt_id: receiptId,
      context_hash: '7f2e8a1b9c4d3e0f',
      catalog_hash: '2a1b3c4d5e6f7a8b',
      policy_hash: '9e8d7c6b5a4f3e2d',
      pool_hash: '1122334455667788',
      registry_hash: 'aabbccddeeff0011',
      phase: 'execute',
      selected: {
        worker: 'pi:KILO_FREE',
        model: 'qwen/qwen3-coder:free',
        effort: 'standard',
        gate: 'zero-secret-leak',
        reason: 'bm25=0.94 · tier=tier2_standard · skill=secure-review-constitution',
      },
      alternatives: [
        {
          worker: 'pi:OPENCODE_FREE',
          model: 'opencode/big-pickle',
          effort: 'standard',
          gate: 'zero-secret-leak',
          reason: 'bm25=0.89 · free pool standby',
        },
      ],
      exclusions: [
        {
          candidate_id: 'claude',
          code: 'COST_GUARD_FREE_FIRST',
          evidence: 'Deferred paid subscription until free pool gate failure',
        },
      ],
      abstention: null,
      created_at: new Date(Date.now() - 90_000).toISOString(),
      caller: 'tg:owner',
      cooked,
    });
    this.runs.push({
      id: '91a4f02c',
      created_at: new Date(Date.now() - 90_000).toISOString(),
      worker: 'pi:KILO_FREE',
      caller: 'tg:owner',
      key_name: 'KILO_FREE',
      model: 'qwen/qwen3-coder:free',
      provider: 'kilo',
      prompt: 'Verify loopback token middleware and Seatbelt SBPL denial rules',
      gate: 'zero-secret-leak',
      state: 'done',
      pid: 41982,
      elapsed_ms: 2140,
      gate_passed: true,
      gate_status: 'passed',
      cost_tier: 'free_tier',
      sandbox_tier: 'seatbelt',
      complexity_tier: 'tier2_standard',
      spec_id: 'spec-auth-hardening',
      error: null,
      output: 'Seatbelt SBPL profile denied ~/.ssh and api.token reads · 14/14 cargo tests passed.',
      task_class: cooked.task_class,
      receipt_id: receiptId,
      cooked,
      tokens_in: 980,
      tokens_out: 1410,
      cognitive_mode: 'verify',
      recall_hits: ['[recall seed-auth | verify | pi:KILO_FREE] Seatbelt SBPL verified cleanly'],
      stall_count: 0,
      steps: [
        { ts: baseTs, stage: 'received', title: 'Prompt received (tg:owner)', detail: 'complexity=tier2_standard (<1ms) · mode=verify', tone: 'info' },
        { ts: baseTs + 0.1, stage: 'cooked', title: 'BM25 matched secure-review-constitution', detail: `Hook ${cooked.selected_hook} · Loop ${cooked.workflow_loop}`, tone: 'route' },
        { ts: baseTs + 0.4, stage: 'routed', title: 'Router leased pi:KILO_FREE', detail: 'Sandbox: seatbelt (SBPL) · $0.00 free tier', tone: 'active' },
        { ts: baseTs + 2.1, stage: 'gate', title: 'Diff scope & gate passed', detail: '14/14 assertions · zero secret leak', tone: 'done' },
      ],
    });
    this.dispatchEvents.push({
      event_id: 'evt-seed-91a4',
      ts: baseTs,
      caller: 'tg:owner',
      router: 'lingonberry-core',
      worker: 'pi:KILO_FREE',
      key_name: 'KILO_FREE',
      provider: 'kilo',
      graph_id: null,
      run_id: '91a4f02c',
      node_id: null,
      status: 'done',
      sandbox_tier: 'seatbelt',
    });
  }

  private getRpmUsedInWindow(keyName: string): number {
    const cutoff = Date.now() / 1000 - 60;
    const hits = (this.rpmWindowHits.get(keyName) ?? []).filter((t) => t >= cutoff);
    this.rpmWindowHits.set(keyName, hits);
    return hits.length;
  }

  private recordRpmHit(keyName: string) {
    const now = Date.now() / 1000;
    const cutoff = now - 60;
    const hits = (this.rpmWindowHits.get(keyName) ?? []).filter((t) => t >= cutoff);
    hits.push(now);
    this.rpmWindowHits.set(keyName, hits);
    this.lastUsedAt.set(keyName, now);
  }

  private emitDispatchEvent(ev: Omit<DispatchEvent, 'event_id' | 'ts' | 'router'>) {
    this.dispatchEvents.unshift({
      event_id: `evt-${Math.random().toString(16).slice(2, 10)}`,
      ts: Date.now() / 1000,
      router: 'lingonberry-core',
      ...ev,
    });
    if (this.dispatchEvents.length > 60) this.dispatchEvents.length = 60;
  }

  private leaseLruFreeWorker(): DiscoveredWorker {
    const now = Date.now() / 1000;
    const freeWorkers = this.discovery.workers.filter(
      (w) => w.cost_tier !== 'metered_paid' && w.key_name
    );
    const ranked = [...freeWorkers].sort((a, b) => {
      const ka = a.key_name!;
      const kb = b.key_name!;
      const coolA = (this.coolingUntil.get(ka) ?? 0) > now ? 1 : 0;
      const coolB = (this.coolingUntil.get(kb) ?? 0) > now ? 1 : 0;
      if (coolA !== coolB) return coolA - coolB;
      const infA = this.inflightByKey.get(ka) ?? 0;
      const infB = this.inflightByKey.get(kb) ?? 0;
      if (infA !== infB) return infA - infB;
      const rpmA = this.getRpmUsedInWindow(ka);
      const rpmB = this.getRpmUsedInWindow(kb);
      if (rpmA !== rpmB) return rpmA - rpmB;
      const luA = this.lastUsedAt.get(ka) ?? 0;
      const luB = this.lastUsedAt.get(kb) ?? 0;
      if (luA !== luB) return luA - luB;
      return ka.localeCompare(kb);
    });
    return ranked[0] ?? this.discovery.workers[0];
  }

  private getWatchdogStatus(activeWorkers: number): WatchdogStatus {
    const ramPct =
      this.simulatedPressure === 'critical' ? 92.4 : this.simulatedPressure === 'warn' ? 82.8 : 54.2;
    const freeDisk =
      this.simulatedPressure === 'critical' ? 4.2 : this.simulatedPressure === 'warn' ? 14.5 : 325.6;
    const maxCap =
      this.simulatedPressure === 'critical' ? 0 : this.simulatedPressure === 'warn' ? 4 : 8;
    const pausedReason =
      this.simulatedPressure === 'critical'
        ? 'Memory pressure critical (92.4% RAM · 4.2 GB free disk) — new worker spawns paused'
        : null;
    const rpmUsed: Record<string, number> = {};
    for (const [prov, keys] of Object.entries(this.discovery.keys)) {
      rpmUsed[prov] = keys.reduce((acc, k) => acc + this.getRpmUsedInWindow(k), 0);
    }
    return {
      memory_pressure: this.simulatedPressure,
      ram_used_pct: ramPct,
      disk_pressure: this.simulatedPressure === 'critical' ? 'critical' : this.simulatedPressure === 'warn' ? 'warn' : 'normal',
      free_disk_gb: freeDisk,
      cpu_pct: this.simulatedPressure === 'critical' ? 89.2 : this.simulatedPressure === 'warn' ? 68.5 : 19.4,
      max_concurrent_workers: maxCap,
      active_workers: activeWorkers,
      paused_reason: pausedReason,
      provider_rpm_used: rpmUsed,
      subscription_burst_used: this.subscriptionBurstUsed,
      subscription_burst_cap: this.subscriptionBurstCap,
    };
  }

  getState(): RouterRuntimeState {
    const now = Date.now() / 1000;
    const workersLive = this.runs
      .filter((r) => r.state === 'running' || r.state === 'leased')
      .map((r) => ({
        pid: r.pid ?? 0,
        worker: r.worker,
        caller: r.caller,
        key: r.key_name,
        model: r.model,
        provider: r.provider,
        run_id: r.id,
        task: r.prompt,
        started: Date.parse(r.created_at) / 1000,
        elapsed_s: Math.max(0, now - Date.parse(r.created_at) / 1000),
        fanout_group: r.fanout_group ?? null,
      }));

    const done = this.runs.filter((r) => r.state === 'done').length;
    const failed = this.runs.filter((r) => r.state === 'failed' || r.state === 'escalated').length;
    const durations = this.runs
      .map((r) => r.elapsed_ms)
      .filter((m): m is number => typeof m === 'number');

    const watchdog = this.getWatchdogStatus(workersLive.length);
    const swarm: SwarmSummary = {
      max_concurrent: watchdog.max_concurrent_workers,
      active_workers: workersLive.length,
      queued_count: this.swarmQueuedIds.length,
      active_leases: [...this.pathLeases],
      merge_queue: [...this.mergeQueue],
    };
    const gateway: GatewayMemorySummary = {
      memory_path: '~/.lingonberry/memory/MEMORY.md',
      steering_dir: '~/.lingonberry/steering/',
      entries_count: this.memoryNotes.length,
      channels: this.channels.map((c) => ({ ...c })),
      recent_notes: [...this.memoryNotes],
    };
    const readiness: ReadinessReport = {
      daemon_ok: true,
      dispatch_ready: true,
      pi_installed: true,
      pi_path: '/Users/dev/.cargo/bin/pi',
      mini_harness_ready: true,
      agents_count: this.discovery.agents.length,
      free_keys_count: 6,
      paid_keys_count: 2,
      external_skills_count: 14,
      indexed_cold_skills_count: this.coldSkills.length,
      prompt_templates_count: this.promptTemplates.length,
      trusted_workspaces_count: this.trustedWorkspaces.length,
      mcp_configured_agents: ['claude', 'codex'],
      mode: 'full-harness',
      recommendations: [
        'pi-rust execution layer verified',
        'Seatbelt (sandbox-exec) + Docker isolation active',
      ],
    };
    const overnight: OvernightSummary = {
      enabled: true,
      free_only: false,
      nightly_budget_usd: 2.0,
      spent_today_usd: this.subscriptionBurstUsed * 0.04,
      runs_tonight: this.specs.filter((s) => s.status === 'completed' || s.status === 'running').length,
      max_runs_per_night: 8,
      tickets: [],
    };

    const snapshot: Snapshot = {
      ts: now,
      overview: {
        running: workersLive.length,
        live_workers: workersLive.length,
        completed_24h: done,
        failed_24h: failed,
        avg_duration_s:
          durations.length > 0
            ? durations.reduce((a, b) => a + b, 0) / durations.length / 1000
            : null,
        cost_24h_usd: Math.round(this.subscriptionBurstUsed * 0.04 * 100) / 100,
        calls_24h: this.runs.length,
        cpu_pct: watchdog.cpu_pct,
      },
      workers: Object.entries(this.discovery.keys).flatMap(([prov, keys]) =>
        keys.map((k) => {
          const cool = Math.max(0, Math.ceil((this.coolingUntil.get(k) ?? 0) - now));
          const inflight = this.inflightByKey.get(k) ?? 0;
          const obs = this.observedRateLimits.get(k);
          const status =
            cool > 0
              ? ('down' as const)
              : inflight > 0
                ? ('active' as const)
                : ('idle' as const);
          return {
            name: k,
            status,
            calls_24h: (this.okByKey.get(k) ?? 0) + inflight,
            ok_24h: this.okByKey.get(k) ?? 0,
            key: k,
            provider: prov,
            cooling_remaining_s: cool,
            rpm_limit: obs ? Math.min(this.providerRpmCaps.get(prov) ?? 40, obs.limit) : (this.providerRpmCaps.get(prov) ?? 40),
            inflight,
            cost_tier: 'free_tier',
            source: 'keychain',
            fail_count: cool > 0 ? 1 : 0,
            last_used_at: this.lastUsedAt.get(k) ?? 0,
            observed_rpm_limit: obs?.limit ?? null,
            observed_rpm_remaining: obs?.remaining ?? null,
          };
        })
      ),
      workers_live: workersLive,
      sessions: this.runs.map((r) => ({
        id: r.id,
        ts: Date.parse(r.created_at) / 1000,
        prompt: r.prompt,
        worker: r.worker,
        caller: r.caller,
        key: r.key_name,
        model: r.model,
        state: r.state,
        duration_s:
          typeof r.elapsed_ms === 'number'
            ? r.elapsed_ms / 1000
            : Math.max(0, now - Date.parse(r.created_at) / 1000),
        reason: r.error,
        output: r.output,
        receipt_id: r.receipt_id,
        cooked: r.cooked,
        steps: r.steps,
        fanout_group: r.fanout_group ?? null,
        failover_from: r.failover_from ?? null,
        escalation_from: r.escalation_from ?? null,
        sandbox_tier: r.sandbox_tier ?? null,
        complexity_tier: r.complexity_tier ?? null,
        spec_id: r.spec_id ?? null,
        cost_tier: r.cost_tier ?? null,
        gate_status: r.gate_status ?? null,
        tokens_in: r.tokens_in ?? null,
        tokens_out: r.tokens_out ?? null,
        cognitive_mode: r.cognitive_mode ?? null,
        recall_hits: r.recall_hits ?? [],
        stall_count: r.stall_count ?? 0,
      })),
      jobs: this.jobs.map((j) => {
        const live = this.cronLive.find((p) => p.job_name === j.name);
        return {
          ...j,
          running_pid: live?.pid ?? null,
          health: live ? 'running' : j.health,
        };
      }),
      cron_live: [...this.cronLive],
      router: { up: true, serve: true, proxy: true },
      system: {
        cpu_pct: watchdog.cpu_pct,
        load1: this.simulatedPressure === 'critical' ? 6.4 : 1.38,
        ram_used_gb: Math.round((24 * (watchdog.ram_used_pct / 100)) * 10) / 10,
        ram_total_gb: 24.0,
        disk_used_gb: Math.round((512 - watchdog.free_disk_gb) * 10) / 10,
        disk_total_gb: 512.0,
        app_cpu_pct: 0.4,
        app_ram_gb: 0.024,
      },
      telemetry: [...this.telemetry],
      readiness,
      overnight,
      watchdog,
      sandbox: { ...this.sandboxHealth },
      swarm,
      gateway,
      specs: this.specs.map((s) => ({ ...s, tasks_dag: s.tasks_dag.map((t) => ({ ...t })) })),
      graphs: this.graphs.map((g) => ({
        ...g,
        nodes: g.nodes.map((n) => ({ ...n })),
        edges: g.edges.map((e) => ({ ...e })),
      })),
      graph_executions: this.graphExecutions.map((ge) => ({
        ...ge,
        node_results: { ...ge.node_results },
        edge_retry_counts: { ...ge.edge_retry_counts },
      })),
      dispatch_events: [...this.dispatchEvents],
      trusted_workspaces: this.trustedWorkspaces.map((w) => ({ ...w })),
      indexed_skills_count: this.coldSkills.length,
      prompt_templates_count: this.promptTemplates.length,
      hermes: {
        enabled: this.learningSettings.hermes_auto_propose,
        auto_apply_passed: this.learningSettings.hermes_auto_apply_passed,
        fts_indexed_runs: this.runs.length,
        priors_count: this.hermesPriors.length,
        pending_proposals: this.hermesProposals.filter((p) => p.status === 'pending').length,
        applied_proposals: this.hermesProposals.filter((p) => p.status === 'applied').length,
        stalled_runs_detected: this.stalledRunsDetected,
        priors: this.hermesPriors.map((p) => ({ ...p })),
        proposals: this.hermesProposals.map((p) => ({ ...p })),
      },
      learning_settings: {
        ...this.learningSettings,
        owner_channel_ids: [...this.learningSettings.owner_channel_ids],
      },
    };

    return {
      mode: 'static-preview',
      snapshot,
      discovery: this.discovery,
      receipts: [...this.receipts],
      selfConfig: this.getSelfConfig(),
      capabilities: {
        live_gemini_available: false,
        discovered_providers: ['kilo', 'opencode', 'nim', 'groq', 'gemini'],
        rust_core_present: true,
        runtime: 'static-sandbox',
      },
      rpmCheck: this.checkRpmHeadroom('all'),
    };
  }

  getSelfConfig(): SelfConfigPlan {
    const entries = [
      {
        target: 'Claude Native MCP Server (mcpServers)',
        scope: 'native-mcp' as const,
        path: '~/.claude.json',
        reason:
          'Registers lingonberry-core mcp natively in Claude Code without relying on passive Markdown hints.',
        snippet: JSON.stringify(
          { mcpServers: { 'lingonberry-router': { command: 'lingonberry-core', args: ['mcp'] } } },
          null,
          2
        ),
      },
      {
        target: 'Codex Native MCP Server ([mcp_servers])',
        scope: 'native-mcp' as const,
        path: '~/.codex/config.toml',
        reason:
          'Merges [mcp_servers.lingonberry_router] cleanly into Codex CLI config while preserving existing settings.',
        snippet: '[mcp_servers.lingonberry_router]\ncommand = "lingonberry-core"\nargs = ["mcp"]',
      },
      {
        target: 'OpenCode Native MCP Entry',
        scope: 'native-mcp' as const,
        path: '~/.config/opencode/opencode.json',
        reason: 'Registers lingonberry-router stdio MCP tools inside OpenCode configuration.',
        snippet: JSON.stringify(
          { mcp: { 'lingonberry-router': { type: 'local', command: ['lingonberry-core', 'mcp'], enabled: true } } },
          null,
          2
        ),
      },
      {
        target: 'Global 5-Tool MCP Skill (~/.agent-skills/lingonberry-router/SKILL.md)',
        scope: 'global' as const,
        path: '~/.agent-skills/lingonberry-router/SKILL.md',
        reason:
          'Guides agents to start with <1.5 KB lb_brief lookups, lazy-read with lb_skill, and fan out independent tasks via lb_fanout.',
        snippet:
          '---\nname: lingonberry-router\ndescription: Compact brief selector and pooled router via lb_brief, lb_skill, lb_run, lb_fanout, lb_status.\n---\n1. Call lb_brief before multi-step work.\n2. Read matching assets lazily with lb_skill.',
      },
      {
        target: 'Shared Cross-Channel Memory (MEMORY.md)',
        scope: 'global' as const,
        path: '~/.lingonberry/memory/MEMORY.md',
        reason: 'Shared context across Telegram, Slack, Discord, and MCP chats.',
        snippet: this.memoryNotes.join('\n'),
      },
      {
        target: 'UserPromptSubmit Brief Hook Script',
        scope: 'session-hook' as const,
        path: '~/.lingonberry/hooks/user-prompt-brief.sh',
        reason: 'Injects <1.5 KB compact brief on matching prompts and prints nothing when no skill matches.',
        snippet: 'exec lingonberry-core brief --hook 2>/dev/null || true',
      },
    ];
    return {
      os: 'macOS Primary (Apple Silicon · SwiftUI + Rust Core)',
      preferred_root: '~/.agent-skills',
      strategy:
        'Optional 5-tool MCP server wiring + <1.5 KB UserPromptSubmit brief hook + lazy cold-vault FTS5 index.',
      targets: entries.map((e) => ({
        ...e,
        status: this.applied.has(e.path) ? 'applied' : 'ready',
      })),
    };
  }

  getDoctorReport(cwd?: string): DoctorReport {
    const base = this.getState();
    const trimmed = cwd?.trim();
    const matched = trimmed
      ? this.trustedWorkspaces.find(
          (w) => w.path === trimmed || trimmed.startsWith(w.path)
        )
      : undefined;
    return {
      ok: true,
      daemon_ok: true,
      dispatch_ready: (base.snapshot.readiness?.free_keys_count ?? 0) > 0,
      token_ok: true,
      needs_keys: false,
      port: 8799,
      agents: base.discovery.agents.length,
      keys: 6,
      workers: base.discovery.workers.length,
      readiness: base.snapshot.readiness!,
      workspace_trust: trimmed
        ? {
            trusted: Boolean(matched),
            reason: matched
              ? 'Verified SHA-256 workspace manifest'
              : 'Workspace contains unverified fnox.toml / .env manifest',
            project_hash: matched?.project_hash ?? deterministicSha256Hex(trimmed).slice(0, 12),
            config_sha256: matched?.config_sha256 ?? null,
            profiles: matched?.profiles ?? [],
          }
        : null,
    };
  }

  searchColdSkills(query: string, limit = 15): { query: string; total_indexed: number; results: SkillIndexEntry[] } {
    const q = query.trim().toLowerCase();
    const matched = !q
      ? this.coldSkills
      : this.coldSkills.filter(
          (s) =>
            s.name.toLowerCase().includes(q) ||
            s.description.toLowerCase().includes(q) ||
            s.tags.some((t) => t.toLowerCase().includes(q))
        );
    return {
      query,
      total_indexed: this.coldSkills.length,
      results: matched.slice(0, limit).map(({ body: _b, ...entry }) => entry),
    };
  }

  readColdSkill(id: string): SkillDocument | null {
    const hit = this.coldSkills.find((s) => s.id === id || s.name === id);
    if (!hit) return null;
    return {
      id: hit.id,
      name: hit.name,
      description: hit.description,
      source: hit.source,
      path: hit.path,
      body: hit.body,
      truncated: false,
      total_bytes: hit.body.length,
    };
  }

  updateVaultPaths(paths: string[]): string[] {
    this.skillVaultPaths = paths.map((p) => p.trim()).filter(Boolean);
    return [...this.skillVaultPaths];
  }

  getSkillVaultPaths(): string[] {
    return [...this.skillVaultPaths];
  }

  listPrompts(category?: string, query?: string): PromptTemplate[] {
    const cat = category?.trim().toLowerCase();
    const q = query?.trim().toLowerCase();
    return this.promptTemplates.filter((p) => {
      if (cat && cat !== 'all' && p.category.toLowerCase() !== cat) return false;
      if (
        q &&
        !p.title.toLowerCase().includes(q) &&
        !p.description.toLowerCase().includes(q) &&
        !p.id.toLowerCase().includes(q)
      ) {
        return false;
      }
      return true;
    });
  }

  renderPromptTemplate(id: string, variables: Record<string, string>): RenderedPrompt {
    const tpl = this.promptTemplates.find((p) => p.id === id) ?? this.promptTemplates[0];
    const missing: string[] = [];
    let rendered = tpl.template;
    for (const v of tpl.variables) {
      const val = variables[v]?.trim();
      if (!val) missing.push(v);
      rendered = rendered.split(`{{${v}}}`).join(val || `<${v}>`);
    }
    return {
      template_id: tpl.id,
      title: tpl.title,
      rendered_prompt: rendered,
      recommended_gate: tpl.recommended_gate,
      capabilities: tpl.capabilities,
      missing_variables: missing,
    };
  }

  trustWorkspaceDir(path: string, profiles: string[]): TrustedWorkspace {
    const cleanPath = path.trim();
    const cleanProfiles = profiles.map((p) => p.trim()).filter(Boolean);
    const entry: TrustedWorkspace = {
      path: cleanPath,
      project_hash: deterministicSha256Hex(cleanPath).slice(0, 12),
      config_sha256: deterministicSha256Hex(`${cleanPath}:${cleanProfiles.join(',')}`),
      profiles: cleanProfiles,
      trusted_at: new Date().toISOString(),
      status: 'trusted',
    };
    this.trustedWorkspaces = [
      entry,
      ...this.trustedWorkspaces.filter((w) => w.path !== cleanPath),
    ];
    return entry;
  }

  revokeWorkspaceTrust(path: string): boolean {
    const before = this.trustedWorkspaces.length;
    this.trustedWorkspaces = this.trustedWorkspaces.filter((w) => w.path !== path);
    return this.trustedWorkspaces.length < before;
  }

  runHygieneSweep(vacuum = false): HygieneReport {
    return {
      pruned_runs: 3,
      pruned_receipts: 3,
      pruned_worktrees: 1,
      deduped_memory_lines: 2,
      vacuumed: vacuum,
      ran_at: new Date().toISOString(),
    };
  }

  classifyComplexity(prompt: string): 'tier1_trivial' | 'tier2_standard' | 'tier3_architect' {
    const lower = prompt.toLowerCase();
    if (
      /\b(architect|swarm|overnight|refactor|security|auth|migration|multi-file|spec|kernel|sandbox)\b/.test(
        lower
      ) ||
      prompt.length > 160
    ) {
      return 'tier3_architect';
    }
    if (/\b(fix|test|debug|route|endpoint|component|parse|build|add|update)\b/.test(lower)) {
      return 'tier2_standard';
    }
    return 'tier1_trivial';
  }

  cook(prompt: string, phase: string, worktree: boolean): CookedPromptInfo {
    const lower = prompt.toLowerCase();
    const isDebug = /\b(bug|fix|error|fail|crash|broken|debug)\b/.test(lower);
    const isSec = /\b(security|secret|key|auth|audit|review|sandbox|seatbelt|token)\b/.test(lower);
    const isSwarm = /\b(swarm|parallel|fanout|worktree|branch|merge|50)\b/.test(lower);
    const skill = isSec
      ? 'secure-review-constitution'
      : isSwarm
        ? 'swarm-worktree-orchestrator'
        : isDebug
          ? 'systematic-debugging'
          : 'deep-retrieval-brief';
    const taskClass = isSec
      ? 'security_audit'
      : isSwarm
        ? 'swarm_parallel'
        : isDebug
          ? 'debug_fix'
          : 'engineering_build';
    const hook = isSec
      ? 'pre-apply-secret-and-diff-guard'
      : isDebug
        ? 'pre-apply-diff-preview'
        : 'worktree-isolation-hook';
    const gate = isSec ? 'zero-secret-leak' : isDebug ? 'test-suite-exit-0' : 'compile-and-lint-pass';
    const loop = isSwarm || isSec ? 'plan-worktree-gate-escalate' : 'fast-worktree-gate';
    const command = worktree
      ? `lingonberry-core run --worktree --sandbox seatbelt --gate ${gate}`
      : `lingonberry-core route --phase ${phase}`;
    return {
      raw_prompt: prompt,
      cooked_prompt: `[Complexity: ${this.classifyComplexity(prompt)} · BM25 Skill: ${skill}]\n[Command: ${command}]\n[Hook: ${hook} · Loop: ${loop}]\n\nObjective: ${prompt}`,
      task_class: taskClass,
      selected_skill: skill,
      selected_command: command,
      selected_hook: hook,
      retrieval_sources: ['~/.agent-skills', '~/.lingonberry/memory/MEMORY.md', '~/Developer/lingonberry-router'],
      gate_policy: gate,
      workflow_loop: loop,
      skills: [skill],
    };
  }

  runPrompt(
    prompt: string,
    caller: string,
    workerId?: string,
    worktree = false,
    simulateFault: 'none' | '429' | 'truncated' | 'gate-escalate' = 'none',
    fanoutGroup: string | null = null,
    sandboxTier: 'seatbelt' | 'docker' = 'seatbelt',
    specId: string | null = null,
    pathGlobs: string[] = ['core/src/**']
  ) {
    if (this.simulatedPressure === 'critical') {
      throw new Error(
        'Watchdog paused new spawns: memory/disk pressure critical (92.4% RAM · 4.2 GB free disk)'
      );
    }
    const now = Date.now() / 1000;
    const complexity = this.classifyComplexity(prompt);
    const { mode: cognitiveMode, signals } = classifyDevelopmentStage(prompt, {
      complexityTier: complexity === 'tier3_architect' ? 'critical' : 'moderate',
      hasActiveSpec: Boolean(specId),
    });
    const recallHits = this.runs
      .filter((r) => {
        const q = prompt.toLowerCase().split(/\s+/).find((w) => w.length > 4);
        return q ? r.prompt.toLowerCase().includes(q) : false;
      })
      .slice(0, 2)
      .map((r) => `[recall ${r.id} | ${r.cognitive_mode ?? 'execute'} | ${r.worker}] ${r.prompt.slice(0, 72)}`);

    const cooked = this.cook(prompt, fanoutGroup ? 'fanout' : 'execute', worktree);
    if (
      this.learningSettings.auto_promote_dag &&
      !specId &&
      shouldAutoPromote(prompt, cognitiveMode, signals, complexity === 'tier3_architect' ? 'critical' : 'moderate')
    ) {
      const autoGraph = chopPromptStructurally(prompt, 4);
      if (autoGraph && !this.graphs.some((g) => g.description === autoGraph.description)) {
        this.graphs.unshift(autoGraph);
      }
    }

    const chosen =
      (workerId ? this.discovery.workers.find((w) => w.id === workerId) : undefined) ??
      this.leaseLruFreeWorker();

    const keyName = chosen.key_name ?? null;
    if (keyName) {
      this.recordRpmHit(keyName);
    }
    this.emitDispatchEvent({
      caller,
      worker: chosen.id,
      key_name: keyName,
      provider: chosen.provider,
      graph_id: specId?.startsWith('graph-') ? specId : null,
      run_id: null,
      node_id: null,
      status: 'running',
      sandbox_tier: sandboxTier,
    });
    const receipt: Receipt = {
      receipt_id: `rcpt-${Math.random().toString(16).slice(2, 10)}`,
      context_hash: Math.random().toString(16).slice(2, 18),
      catalog_hash: '2a1b3c4d5e6f7a8b',
      policy_hash: '9e8d7c6b5a4f3e2d',
      pool_hash: '1122334455667788',
      registry_hash: 'aabbccddeeff0011',
      phase: fanoutGroup ? 'fanout' : 'execute',
      selected: {
        worker: chosen.id,
        model: chosen.model,
        effort: complexity === 'tier3_architect' ? 'high' : 'standard',
        gate: cooked.gate_policy,
        reason: `bm25=0.95 · mode=${cognitiveMode} · tier=${complexity} · skill=${cooked.selected_skill}`,
      },
      alternatives: [
        {
          worker: 'pi:OPENCODE_FREE',
          model: 'opencode/big-pickle',
          effort: 'standard',
          gate: cooked.gate_policy,
          reason: 'standby free pool',
        },
        {
          worker: 'claude',
          model: 'claude-sonnet-4',
          effort: 'high',
          gate: cooked.gate_policy,
          reason: 'escalation target on gate failure',
        },
      ],
      exclusions: [],
      abstention: null,
      created_at: new Date().toISOString(),
      caller,
      cooked,
    };
    this.receipts.unshift(receipt);

    const runId = Math.random().toString(16).slice(2, 10);
    const pid = this.nextPid++;
    if (keyName) {
      this.inflightByKey.set(keyName, (this.inflightByKey.get(keyName) ?? 0) + 1);
    }

    const worktreePath = `/tmp/lb-wt/${runId}`;
    this.pathLeases.unshift({
      run_id: runId,
      repo_root: '~/Developer/lingonberry-router',
      globs: pathGlobs,
      worktree_path: worktreePath,
      sandbox_tier: sandboxTier,
      lease_state: 'active',
    });
    if (this.pathLeases.length > 24) this.pathLeases.length = 24;

    const steps: SessionStep[] = [
      {
        ts: now,
        stage: 'received',
        title: `Prompt received (${caller})`,
        detail: `Stage 1 complexity=${complexity} · mode=${cognitiveMode} (<1ms)`,
        tone: 'info',
      },
      {
        ts: now + 0.12,
        stage: 'cooked',
        title: `BM25 matched ${cooked.selected_skill}`,
        detail: `Hook ${cooked.selected_hook} · Loop ${cooked.workflow_loop ?? 'fast-gate'} · ${recallHits.length} FTS recall hits`,
        tone: 'route',
      },
      {
        ts: now + 0.3,
        stage: 'routed',
        title: `Leased ${chosen.id} (${sandboxTier})`,
        detail: keyName
          ? `Key ${keyName} · globs ${pathGlobs.join(', ')}`
          : `CLI (${chosen.agent}) · globs ${pathGlobs.join(', ')}`,
        tone: 'active',
      },
    ];

    const run: Run = {
      id: runId,
      created_at: new Date().toISOString(),
      worker: chosen.id,
      caller,
      key_name: keyName,
      model: chosen.model,
      provider: chosen.provider,
      prompt,
      gate: cooked.gate_policy,
      state: 'running',
      pid,
      elapsed_ms: null,
      gate_passed: null,
      gate_status: 'pending',
      cost_tier: chosen.cost_tier ?? 'free_tier',
      sandbox_tier: sandboxTier,
      complexity_tier: complexity,
      spec_id: specId,
      worktree_path: worktreePath,
      error: null,
      output: null,
      task_class: cooked.task_class,
      receipt_id: receipt.receipt_id,
      cooked,
      steps,
      fanout_group: fanoutGroup,
      failover_from: null,
      escalation_from: null,
      cognitive_mode: cognitiveMode,
      recall_hits: recallHits,
      stall_count: 0,
    };
    this.runs.unshift(run);
    if (this.runs.length > 80) this.runs.length = 80;
    this.recordRoutingOutcome(cognitiveMode, cooked.task_class, chosen.id, chosen.model ?? null, true, 1950);

    if (simulateFault === 'gate-escalate') {
      setTimeout(() => {
        const target = this.runs.find((r) => r.id === runId);
        if (!target || target.state !== 'running') return;
        if (target.key_name) {
          this.inflightByKey.set(
            target.key_name,
            Math.max(0, (this.inflightByKey.get(target.key_name) ?? 1) - 1)
          );
        }
        const fromWorker = target.worker;
        target.escalation_from = fromWorker;
        target.worker = 'claude';
        target.key_name = null;
        target.model = 'claude-sonnet-4';
        target.provider = 'claude';
        target.cost_tier = 'metered_paid';
        this.subscriptionBurstUsed = Math.min(this.subscriptionBurstCap, this.subscriptionBurstUsed + 1);
        target.steps?.push({
          ts: Date.now() / 1000,
          stage: 'escalated',
          title: `Gate failed on ${fromWorker} → escalated to claude`,
          detail: `5h burst guard ${this.subscriptionBurstUsed}/${this.subscriptionBurstCap} · budget check passed`,
          tone: 'warn',
        });

        setTimeout(() => {
          const latest = this.runs.find((r) => r.id === runId);
          if (!latest || latest.state !== 'running') return;
          latest.state = 'done';
          latest.elapsed_ms = Math.max(150, Date.now() - Date.parse(latest.created_at));
          latest.gate_passed = true;
          latest.gate_status = 'passed';
          latest.tokens_in = 1480;
          latest.tokens_out = 910;
          latest.output = `Escalated from ${fromWorker} to claude (claude-sonnet-4) after verification gate failure · diff scope clean · gate passed.`;
          latest.steps?.push({
            ts: Date.now() / 1000,
            stage: 'gate',
            title: 'Escalation gate & merge check passed',
            detail: `Diff guard verified · ${latest.tokens_in} in / ${latest.tokens_out} out`,
            tone: 'done',
          });
          this.releaseLeaseAndEnqueueMerge(runId, cooked.gate_policy);
        }, 1600);
      }, 1100);
      return;
    }

    if (simulateFault === '429' || simulateFault === 'truncated') {
      setTimeout(() => {
        const target = this.runs.find((r) => r.id === runId);
        if (!target || target.state !== 'running') return;
        const failedKey = target.key_name ?? 'KILO_FREE';
        this.inflightByKey.set(failedKey, Math.max(0, (this.inflightByKey.get(failedKey) ?? 1) - 1));
        this.coolingUntil.set(failedKey, Date.now() / 1000 + 20);
        const fbWorker =
          this.discovery.workers.find((w) => w.key_name && w.key_name !== failedKey) ?? chosen;
        const fbKey = fbWorker.key_name ?? 'NIM_1';
        this.inflightByKey.set(fbKey, (this.inflightByKey.get(fbKey) ?? 0) + 1);
        target.steps?.push({
          ts: Date.now() / 1000,
          stage: 'failover',
          title: `Auto-failover ${failedKey} → ${fbKey}`,
          detail:
            simulateFault === '429'
              ? 'HTTP 429 burst detected · cooling primary slot'
              : 'Truncated output detected · retrying sibling free slot',
          tone: 'warn',
        });
        target.worker = fbWorker.id;
        target.key_name = fbKey;
        target.failover_from = failedKey;
        setTimeout(() => {
          const latest = this.runs.find((r) => r.id === runId);
          if (!latest || latest.state !== 'running') return;
          latest.state = 'done';
          latest.elapsed_ms = Math.max(100, Date.now() - Date.parse(latest.created_at));
          latest.gate_passed = true;
          latest.gate_status = 'passed';
          latest.tokens_in = 1120;
          latest.tokens_out = 680;
          latest.output = `Recovered on ${fbWorker.id} (${fbKey}) after ${simulateFault} · gate passed.`;
          latest.steps?.push({
            ts: Date.now() / 1000,
            stage: 'gate',
            title: 'Execution completed after retry',
            detail: `Gate ${cooked.gate_policy} passed`,
            tone: 'done',
          });
          this.inflightByKey.set(fbKey, Math.max(0, (this.inflightByKey.get(fbKey) ?? 1) - 1));
          this.okByKey.set(fbKey, (this.okByKey.get(fbKey) ?? 0) + 1);
          this.releaseLeaseAndEnqueueMerge(runId, cooked.gate_policy);
        }, 1600);
      }, 1100);
      return;
    }

    setTimeout(() => {
      const target = this.runs.find((r) => r.id === runId);
      if (!target || target.state !== 'running') return;
      target.state = 'done';
      target.elapsed_ms = Math.max(100, Date.now() - Date.parse(target.created_at));
      target.gate_passed = true;
      target.gate_status = 'passed';
      target.tokens_in = 840;
      target.tokens_out = 510;
      target.output = `Executed on ${chosen.id}${keyName ? ` (${keyName})` : ''} under ${sandboxTier} · ${cooked.selected_skill} · gate passed.`;
      target.steps?.push({
        ts: Date.now() / 1000,
        stage: 'gate',
        title: 'Diff scope & verification gate passed',
        detail: `${target.tokens_in} in / ${target.tokens_out} out`,
        tone: 'done',
      });
      if (keyName) {
        this.inflightByKey.set(keyName, Math.max(0, (this.inflightByKey.get(keyName) ?? 1) - 1));
        this.okByKey.set(keyName, (this.okByKey.get(keyName) ?? 0) + 1);
      }
      this.releaseLeaseAndEnqueueMerge(runId, cooked.gate_policy);
    }, 2600);
  }

  private releaseLeaseAndEnqueueMerge(runId: string, gateCmd: string) {
    const lease = this.pathLeases.find((l) => l.run_id === runId);
    if (lease) {
      lease.lease_state = 'released';
    }
    this.mergeQueue.unshift({
      run_id: runId,
      repo_root: '~/Developer/lingonberry-router',
      branch_or_worktree: `/tmp/lb-wt/${runId}`,
      gate_cmd: gateCmd,
      status: 'merged',
      attempt: 1,
    });
    if (this.mergeQueue.length > 16) this.mergeQueue.length = 16;
  }

  runFanout(prompt: string, caller: string, worktree = false) {
    const group = `fan-${Math.random().toString(16).slice(2, 8)}`;
    const branches = [
      { label: `[Branch 1/3 · Architecture] ${prompt}`, glob: ['core/src/server.rs'] },
      { label: `[Branch 2/3 · Tests & Gate] ${prompt}`, glob: ['tests/**'] },
      { label: `[Branch 3/3 · Security Review] ${prompt}`, glob: ['core/src/sandbox.rs'] },
    ];
    const freeWorkers = this.discovery.workers.filter((w) => w.cost_tier !== 'metered_paid');
    branches.forEach((b, i) => {
      const w = freeWorkers[i % freeWorkers.length];
      this.runPrompt(b.label, caller, w.id, worktree, 'none', group, 'seatbelt', null, b.glob);
    });
  }

  dispatchSwarmBatch(count: number, caller = 'swarm:coordinator') {
    if (this.simulatedPressure === 'critical') {
      throw new Error('Swarm blocked by Watchdog: RAM/Disk pressure is critical.');
    }
    const clamped = Math.max(1, Math.min(50, count));
    const watchdog = this.getWatchdogStatus(
      this.runs.filter((r) => r.state === 'running' || r.state === 'leased').length
    );
    const maxCap = Math.max(1, watchdog.max_concurrent_workers);
    const group = `swarm-${clamped}-${Math.random().toString(16).slice(2, 6)}`;
    const freeWorkers = this.discovery.workers.filter((w) => w.cost_tier !== 'metered_paid');
    const activeBatch = Math.min(clamped, maxCap);
    const queuedCount = Math.max(0, clamped - activeBatch);

    for (let i = 0; i < activeBatch; i += 1) {
      const pathTarget = DEFAULT_PATH_POOL[i % DEFAULT_PATH_POOL.length];
      const w = freeWorkers[i % freeWorkers.length];
      this.runPrompt(
        `[Swarm ${i + 1}/${clamped}] Verify & patch ${pathTarget}`,
        caller,
        w.id,
        true,
        i === activeBatch - 1 && clamped >= 12 ? 'gate-escalate' : 'none',
        group,
        'seatbelt',
        'spec-auth-hardening',
        [pathTarget]
      );
    }

    if (queuedCount > 0) {
      const queuedIds = Array.from({ length: queuedCount }, (_, idx) => `${group}-q${idx + 1}`);
      this.swarmQueuedIds.push(...queuedIds);
      this.mergeQueue.unshift({
        run_id: `${group}-merge`,
        repo_root: '~/Developer/lingonberry-router',
        branch_or_worktree: `queue (${queuedCount} waiting on semaphore ${maxCap})`,
        gate_cmd: 'cargo test && diff-scope-guard',
        status: 'verifying',
        attempt: 1,
      });
      // Drain semaphore queue smoothly over ~3s
      setTimeout(() => {
        this.swarmQueuedIds = this.swarmQueuedIds.filter((id) => !id.startsWith(group));
        const mq = this.mergeQueue.find((m) => m.run_id === `${group}-merge`);
        if (mq) mq.status = 'merged';
      }, 3600);
    }
  }

  setSimulatedPressure(level: 'normal' | 'warn' | 'critical') {
    this.simulatedPressure = level;
  }

  createKiroSpec(params: {
    title: string;
    goal: string;
    allowed_path_globs: string[];
    gate_cmd: string;
    sandbox_tier: 'seatbelt' | 'docker';
    max_budget_usd: number;
  }): KiroSpecManifest {
    const id = `spec-${params.title
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-|-$/g, '')
      .slice(0, 24)}-${Math.random().toString(16).slice(2, 6)}`;
    const req = `# Requirements\n- ${params.goal}\n- Enforce strict path globs: ${params.allowed_path_globs.join(', ')}`;
    const design = `# Design\n- Sandbox: ${params.sandbox_tier}\n- Verification gate: ${params.gate_cmd}`;
    const body = `${req}|${design}|${params.allowed_path_globs.join(',')}|${params.gate_cmd}`;
    const spec: KiroSpecManifest = {
      spec_id: id,
      title: params.title,
      goal: params.goal,
      repo_root: '~/Developer/lingonberry-router',
      requirements_md: req,
      design_md: design,
      tasks_dag: [
        {
          task_id: `${id}-wave-1`,
          wave: 1,
          title: params.title,
          path_globs: params.allowed_path_globs,
          gate_cmd: params.gate_cmd,
          status: 'pending',
        },
      ],
      allowed_path_globs: params.allowed_path_globs,
      forbidden_actions: ['git push --force', 'rm -rf', 'chmod 777'],
      gate_cmd: params.gate_cmd,
      sandbox_tier: params.sandbox_tier,
      max_budget_usd: params.max_budget_usd,
      sha256_digest: deterministicSha256Hex(body),
      approved_at: null,
      status: 'draft',
      created_at: new Date().toISOString(),
    };
    this.specs.unshift(spec);
    return spec;
  }

  approveKiroSpec(specId: string) {
    const spec = this.specs.find((s) => s.spec_id === specId);
    if (!spec) throw new Error(`Spec ${specId} not found`);
    spec.approved_at = new Date().toISOString();
    spec.status = 'approved';
    this.memoryNotes.unshift(
      `[${new Date().toISOString().slice(11, 16)}Z] owner — Signed Kiro spec ${spec.spec_id} (sha256:${spec.sha256_digest.slice(0, 12)}…).`
    );
  }

  runApprovedSpec(specId: string) {
    const spec = this.specs.find((s) => s.spec_id === specId);
    if (!spec) throw new Error(`Spec ${specId} not found`);
    if (spec.status !== 'approved' && spec.status !== 'completed') {
      throw new Error(
        `Spec Lock Blocked: "${spec.title}" is status="${spec.status}". Cryptographic SHA-256 owner sign-off is required before overnight/worker execution.`
      );
    }
    spec.status = 'running';
    for (const t of spec.tasks_dag) t.status = 'running';
    this.runPrompt(
      `[Kiro Spec ${spec.spec_id}] ${spec.goal}`,
      `spec:${spec.spec_id}`,
      'pi:KILO_FREE',
      true,
      'none',
      null,
      spec.sandbox_tier === 'docker' ? 'docker' : 'seatbelt',
      spec.spec_id,
      spec.allowed_path_globs
    );
    setTimeout(() => {
      spec.status = 'completed';
      for (const t of spec.tasks_dag) t.status = 'done';
    }, 2700);
  }

  toggleChannelBridge(id: string) {
    const ch = this.channels.find((c) => c.id === id);
    if (!ch) return;
    ch.enabled = !ch.enabled;
    ch.connected = ch.enabled;
  }

  appendMemoryNote(note: string) {
    const trimmed = note.trim();
    if (!trimmed) return;
    this.memoryNotes.unshift(`[${new Date().toISOString().slice(11, 16)}Z] web:owner — ${trimmed}`);
    if (this.memoryNotes.length > 20) this.memoryNotes.length = 20;
  }

  setIdlePreview() {
    for (const r of this.runs) {
      if (r.state === 'running' || r.state === 'leased') {
        r.state = 'done';
        r.elapsed_ms = r.elapsed_ms ?? 1400;
        r.gate_passed = true;
        r.gate_status = 'passed';
        r.output = r.output ?? 'Completed cleanly.';
      }
    }
    this.inflightByKey.clear();
    this.swarmQueuedIds = [];
    for (const l of this.pathLeases) l.lease_state = 'released';
  }

  killPid(pid: number) {
    const target = this.runs.find((r) => r.pid === pid && r.state === 'running');
    if (!target) return;
    target.state = 'failed';
    target.gate_passed = false;
    target.gate_status = 'killed';
    target.elapsed_ms = Math.max(100, Date.now() - Date.parse(target.created_at));
    target.error = `killed by user (pid ${pid})`;
    target.steps?.push({
      ts: Date.now() / 1000,
      stage: 'killed',
      title: `Process PID ${pid} terminated`,
      detail: 'SIGTERM issued via router · lease released',
      tone: 'warn',
    });
    if (target.key_name) {
      this.inflightByKey.set(
        target.key_name,
        Math.max(0, (this.inflightByKey.get(target.key_name) ?? 1) - 1)
      );
    }
    const lease = this.pathLeases.find((l) => l.run_id === target.id);
    if (lease) lease.lease_state = 'released';
  }

  killCronPid(pid: number) {
    this.cronLive = this.cronLive.filter((p) => p.pid !== pid);
  }

  resetKey(name: string) {
    this.coolingUntil.delete(name);
  }

  setRpmLimit(target: string, rpm: number) {
    const clamped = Math.max(5, Math.min(300, Math.round(rpm)));
    for (const [prov, keys] of Object.entries(this.discovery.keys)) {
      if (prov === target || keys.includes(target)) {
        this.providerRpmCaps.set(prov, clamped);
        return;
      }
    }
  }

  toggleJob(name: string) {
    const job = this.jobs.find((j) => j.name === name);
    if (!job || job.read_only) return;
    job.paused = !job.paused;
    job.next_in_s = job.paused ? null : (job.every_s ?? 300);
    job.health = job.paused ? 'paused' : 'healthy';
    job.log_tail.push(job.paused ? 'paused by operator' : 'resumed by operator');
  }

  toggleWatchdog(name: string) {
    const job = this.jobs.find((j) => j.name === name);
    if (!job || job.read_only) return;
    job.auto_restart = !job.auto_restart;
    job.log_tail.push(`watchdog KeepAlive ${job.auto_restart ? 'enabled' : 'disabled'}`);
  }

  healJob(name: string) {
    const job = this.jobs.find((j) => j.name === name);
    if (!job || job.read_only) return;
    job.paused = false;
    job.rc = 0;
    job.crash_count = 0;
    job.restart_count += 1;
    job.last_error = null;
    job.health = 'auto_healed';
    job.next_in_s = job.every_s ?? 300;
    job.log_tail.push('watchdog healed job state & cleared crash lock');
  }

  simulateCrash(name: string) {
    const job = this.jobs.find((j) => j.name === name);
    if (!job || job.read_only) return;
    job.last = Date.now() / 1000;
    job.rc = 137;
    job.crash_count += 1;
    job.last_error = 'SIGKILL OOM / unhandled timeout (simulated)';
    if (job.auto_restart) {
      job.restart_count += 1;
      job.health = 'auto_healed';
      job.log_tail.push('crash detected (rc=137) -> KeepAlive auto-restarted');
    } else {
      job.health = 'crashed';
      job.log_tail.push('crashed (rc=137): SIGKILL OOM');
    }
  }

  runJob(name: string) {
    const job = this.jobs.find((j) => j.name === name);
    if (!job || job.read_only) return;
    job.last = Date.now() / 1000;
    job.rc = 0;
    job.health = 'healthy';
    job.log_tail.push(`manual run triggered for ${name}`);
    this.runPrompt(job.prompt || `Run scheduled job ${job.name}`, `cron:${job.name}`);
  }

  addJob(params: {
    name: string;
    every_s: number;
    schedule?: string;
    command?: string;
    prompt: string;
    auto_restart?: boolean;
  }) {
    this.jobs.push({
      name: params.name,
      source: 'lingonberry',
      scope: 'managed',
      read_only: false,
      schedule: params.schedule || `every ${params.every_s}s`,
      command: params.command || `lingonberry-core run "${params.prompt}"`,
      every_s: params.every_s,
      last: null,
      rc: null,
      paused: false,
      next_in_s: params.every_s,
      prompt: params.prompt,
      health: 'healthy',
      running_pid: null,
      crash_count: 0,
      restart_count: 0,
      auto_restart: params.auto_restart ?? true,
      last_error: null,
      log_tail: ['Scheduled with watchdog monitoring'],
    });
  }

  applySelfConfig(paths: string[]) {
    for (const p of paths) this.applied.add(p);
  }

  checkRpmHeadroom(provider = 'all'): RpmCheckResult {
    const now = Date.now() / 1000;
    const keys: KeyRpmMetric[] = [];
    for (const [prov, keyList] of Object.entries(this.discovery.keys)) {
      if (provider !== 'all' && prov !== provider) continue;
      for (const k of keyList) {
        const cool = Math.max(0, Math.ceil((this.coolingUntil.get(k) ?? 0) - now));
        const used = this.getRpmUsedInWindow(k);
        const obs = this.observedRateLimits.get(k);
        const cap = obs ? Math.min(this.providerRpmCaps.get(prov) ?? 40, obs.limit) : (this.providerRpmCaps.get(prov) ?? 40);
        const headroom = cool > 0 ? 0 : Math.max(0, cap - used);
        keys.push({
          key_name: k,
          provider: prov,
          rpm_limit: cap,
          rpm_used: used,
          headroom: obs && cool === 0 ? Math.min(headroom, obs.remaining) : headroom,
          inflight: this.inflightByKey.get(k) ?? 0,
          cooling_remaining_s: cool,
          last_used_at: this.lastUsedAt.get(k) ?? 0,
          observed_rpm_limit: obs?.limit ?? null,
          observed_rpm_remaining: obs?.remaining ?? null,
        });
      }
    }
    keys.sort((a, b) => {
      const ca = a.cooling_remaining_s > 0 ? 1 : 0;
      const cb = b.cooling_remaining_s > 0 ? 1 : 0;
      if (ca !== cb) return ca - cb;
      if (a.inflight !== b.inflight) return a.inflight - b.inflight;
      if (a.rpm_used !== b.rpm_used) return a.rpm_used - b.rpm_used;
      if (a.last_used_at !== b.last_used_at) return a.last_used_at - b.last_used_at;
      return a.key_name.localeCompare(b.key_name);
    });
    const totalLimit = keys.reduce((s, k) => s + k.rpm_limit, 0);
    const totalUsed = keys.reduce((s, k) => s + k.rpm_used, 0);
    const totalHeadroom = keys.reduce((s, k) => s + k.headroom, 0);
    const coolingKeys = keys.filter((k) => k.cooling_remaining_s > 0);
    const recommended = keys.find((k) => k.cooling_remaining_s === 0 && k.headroom > 0);
    return {
      allowed: Boolean(recommended),
      provider,
      rpm_limit: totalLimit,
      rpm_used: totalUsed,
      headroom: totalHeadroom,
      cooling_keys: coolingKeys.length,
      recommended_key: recommended?.key_name ?? null,
      recommended_wait_s: recommended
        ? 0
        : coolingKeys.length > 0
          ? Math.min(...coolingKeys.map((k) => k.cooling_remaining_s))
          : 5,
      keys,
    };
  }

  simulate429Rotation(provider = 'all'): RpmCheckResult {
    const before = this.checkRpmHeadroom(provider);
    const target =
      before.keys.find((k) => k.cooling_remaining_s === 0) ?? before.keys[0];
    if (target) {
      this.coolingUntil.set(target.key_name, Date.now() / 1000 + 20);
      this.observedRateLimits.set(target.key_name, {
        limit: target.rpm_limit,
        remaining: 0,
      });
      const after = this.checkRpmHeadroom(provider);
      this.emitDispatchEvent({
        caller: 'rpm:guard',
        worker: after.recommended_key ? `pi:${after.recommended_key}` : 'cooldown',
        key_name: after.recommended_key ?? target.key_name,
        provider: target.provider,
        status: `429_rotated:${target.key_name}->${after.recommended_key ?? 'wait'}`,
        sandbox_tier: 'proxy',
      });
      return after;
    }
    return before;
  }

  createGraphSpec(params: {
    name: string;
    description: string;
    max_global_iterations?: number;
    nodes: GraphNode[];
    edges: GraphEdge[];
  }): GraphSpec {
    if (!params.name.trim()) {
      throw new Error('Graph name cannot be empty.');
    }
    if (params.nodes.length === 0) {
      throw new Error('Graph requires at least one node.');
    }
    const nodeIds = new Set(params.nodes.map((n) => n.id));
    for (const e of params.edges) {
      if (!nodeIds.has(e.from) || !nodeIds.has(e.to)) {
        throw new Error(`Edge ${e.from} -> ${e.to} references an unknown node.`);
      }
    }
    // Enforce cycle safety matching Rust GraphBuilder: any directed cycle must contain an on_failure_retry edge with max_iterations >= 1
    const adj = new Map<string, GraphEdge[]>();
    for (const e of params.edges) {
      adj.set(e.from, [...(adj.get(e.from) ?? []), e]);
    }
    const visiting = new Set<string>();
    const visited = new Set<string>();
    const stack: GraphEdge[] = [];
    const dfs = (u: string) => {
      visiting.add(u);
      for (const edge of adj.get(u) ?? []) {
        stack.push(edge);
        if (visiting.has(edge.to)) {
          const cycleEdges: GraphEdge[] = [];
          for (let i = stack.length - 1; i >= 0; i -= 1) {
            cycleEdges.push(stack[i]);
            if (stack[i].from === edge.to) break;
          }
          const hasBoundedRetry = cycleEdges.some(
            (ce) => ce.condition === 'on_failure_retry' && ce.max_iterations >= 1
          );
          if (!hasBoundedRetry) {
            throw new Error(
              `Unbounded cycle detected reaching "${edge.to}" without an on_failure_retry edge (max_iterations >= 1).`
            );
          }
        } else if (!visited.has(edge.to)) {
          dfs(edge.to);
        }
        stack.pop();
      }
      visiting.delete(u);
      visited.add(u);
    };
    for (const n of params.nodes) {
      if (!visited.has(n.id)) dfs(n.id);
    }

    const id = `graph-${params.name
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-|-$/g, '')
      .slice(0, 24)}-${Math.random().toString(16).slice(2, 6)}`;
    const spec: GraphSpec = {
      id,
      name: params.name.trim(),
      description: params.description.trim() || 'Custom GraphBuilder DAG workflow',
      created_at: new Date().toISOString(),
      sha256_digest: deterministicSha256Hex(JSON.stringify({ id, nodes: params.nodes, edges: params.edges })),
      max_global_iterations: Math.max(1, params.max_global_iterations ?? 8),
      nodes: params.nodes,
      edges: params.edges,
    };
    this.graphs.unshift(spec);
    return spec;
  }

  runGraphSpec(graphId: string): GraphExecutionState {
    const graph = this.graphs.find((g) => g.id === graphId);
    if (!graph) throw new Error(`Graph ${graphId} not found`);
    const incoming = new Set(graph.edges.map((e) => e.to));
    const roots = graph.nodes.filter((n) => !incoming.has(n.id)).map((n) => n.id);
    const initial = roots.length > 0 ? roots : graph.nodes[0] ? [graph.nodes[0].id] : [];
    const nowIso = new Date().toISOString();
    const exec: GraphExecutionState = {
      execution_id: `gexec-${Math.random().toString(16).slice(2, 10)}`,
      graph_id: graph.id,
      graph_name: graph.name,
      status: 'running',
      created_at: nowIso,
      updated_at: nowIso,
      current_wave: 0,
      active_node_ids: initial,
      completed_node_ids: [],
      node_results: {},
      edge_retry_counts: {},
      waiting_checkpoint: null,
      error: null,
    };
    this.graphExecutions.unshift(exec);
    if (this.graphExecutions.length > 24) this.graphExecutions.length = 24;
    this.advanceGraphWave(exec.execution_id, graph);
    return exec;
  }

  private advanceGraphWave(executionId: string, graph: GraphSpec) {
    const step = () => {
      const exec = this.graphExecutions.find((e) => e.execution_id === executionId);
      if (!exec || exec.status === 'completed' || exec.status === 'failed') return;
      const queue = [...exec.active_node_ids];
      if (queue.length === 0) {
        exec.status = 'completed';
        exec.updated_at = new Date().toISOString();
        return;
      }

      const nextWave: string[] = [];
      for (const nid of queue) {
        const node = graph.nodes.find((n) => n.id === nid);
        if (!node) continue;
        if (node.kind === 'human_checkpoint') {
          exec.status = 'waiting_human';
          exec.waiting_checkpoint = {
            node_id: node.id,
            label: node.label,
            message: node.prompt ?? `Approve checkpoint '${node.label}'`,
            created_at: new Date().toISOString(),
          };
          exec.active_node_ids = [node.id];
          exec.updated_at = new Date().toISOString();
          this.emitDispatchEvent({
            caller: `graph:${graph.id}`,
            worker: 'checkpoint:owner',
            graph_id: graph.id,
            node_id: node.id,
            status: 'waiting_human',
            sandbox_tier: 'checkpoint',
          });
          return;
        }

        const chosen = this.leaseLruFreeWorker();
        if (node.kind === 'agent' || node.kind === 'nested_graph') {
          if (chosen.key_name) this.recordRpmHit(chosen.key_name);
          this.emitDispatchEvent({
            caller: `graph:${graph.id}`,
            worker: chosen.id,
            key_name: chosen.key_name,
            provider: chosen.provider,
            graph_id: graph.id,
            node_id: node.id,
            status: 'done',
            sandbox_tier: node.sandbox_tier ?? 'seatbelt',
          });
        }
        const prevAttempts = exec.node_results[node.id]?.attempts ?? 0;
        exec.node_results[node.id] = {
          node_id: node.id,
          status: node.kind === 'gate' ? 'passed' : 'done',
          output:
            node.kind === 'gate'
              ? `Gate ${node.gate_cmd ?? 'test'} verified cleanly`
              : `Executed via ${chosen.id} (${chosen.key_name ?? 'local'})`,
          gate_passed: true,
          attempts: prevAttempts + 1,
        };
        if (!exec.completed_node_ids.includes(node.id)) {
          exec.completed_node_ids.push(node.id);
        }
        for (const edge of graph.edges.filter((e) => e.from === node.id)) {
          if (
            edge.condition === 'always' ||
            edge.condition === 'gate_passed' ||
            edge.condition === 'output_contains'
          ) {
            if (!nextWave.includes(edge.to)) nextWave.push(edge.to);
          }
        }
      }

      exec.current_wave += 1;
      exec.active_node_ids = nextWave;
      exec.updated_at = new Date().toISOString();
      if (exec.active_node_ids.length === 0) {
        exec.status = 'completed';
        return;
      }
      setTimeout(step, 700);
    };

    setTimeout(step, 550);
  }

  resumeGraphExecution(
    graphId: string,
    executionId: string,
    action: 'approve' | 'reject',
    note?: string
  ): GraphExecutionState {
    const graph = this.graphs.find((g) => g.id === graphId);
    const exec = this.graphExecutions.find(
      (e) => e.execution_id === executionId && e.graph_id === graphId
    );
    if (!graph || !exec) throw new Error('Graph execution not found');
    const cpNodeId = exec.waiting_checkpoint?.node_id ?? exec.active_node_ids[0];
    if (action === 'reject') {
      exec.status = 'failed';
      exec.error = note?.trim() || 'Rejected at human checkpoint';
      exec.waiting_checkpoint = null;
      exec.active_node_ids = [];
      exec.updated_at = new Date().toISOString();
      return exec;
    }
    if (cpNodeId) {
      if (!exec.completed_node_ids.includes(cpNodeId)) {
        exec.completed_node_ids.push(cpNodeId);
      }
      exec.node_results[cpNodeId] = {
        node_id: cpNodeId,
        status: 'approved',
        output: note?.trim() || 'Approved by operator',
        gate_passed: true,
        attempts: 1,
      };
      const next = graph.edges
        .filter((e) => e.from === cpNodeId && e.condition !== 'on_failure_retry')
        .map((e) => e.to);
      exec.active_node_ids = next;
    }
    exec.waiting_checkpoint = null;
    exec.updated_at = new Date().toISOString();
    if (exec.active_node_ids.length === 0) {
      exec.status = 'completed';
    } else {
      exec.status = 'running';
      this.advanceGraphWave(exec.execution_id, graph);
    }
    this.emitDispatchEvent({
      caller: 'operator:review',
      worker: `graph:${graph.id}`,
      graph_id: graph.id,
      node_id: cpNodeId ?? null,
      status: 'approved',
      sandbox_tier: 'checkpoint',
    });
    return exec;
  }

  private recordRoutingOutcome(
    cognitiveMode: string,
    taskClass: string,
    worker: string,
    model: string | null,
    succeeded: boolean,
    elapsedMs: number
  ) {
    const key = `${cognitiveMode}:${taskClass}:${worker}`;
    const existing = this.hermesPriors.find((p) => p.key === key);
    if (existing) {
      existing.attempts += 1;
      if (succeeded) existing.successes += 1;
      existing.avg_elapsed_ms = Math.round((existing.avg_elapsed_ms * 0.7) + (elapsedMs * 0.3));
      existing.updated_at = Date.now() / 1000;
    } else {
      this.hermesPriors.unshift({
        key,
        cognitive_mode: cognitiveMode,
        task_class: taskClass,
        worker,
        model,
        attempts: 1,
        successes: succeeded ? 1 : 0,
        stalls: 0,
        avg_elapsed_ms: elapsedMs,
        updated_at: Date.now() / 1000,
      });
    }
  }

  proposeHermesFromFailures(): SkillPatchProposal[] {
    const id = `prop-${Math.random().toString(16).slice(2, 8)}`;
    const newProposal: SkillPatchProposal = {
      id,
      created_at: new Date().toISOString(),
      status: this.learningSettings.hermes_auto_apply_passed ? 'applied' : 'pending',
      target_path: `steering/${id}.md`,
      title: 'Anti-Stall & Worktree Scope Pre-Flight Guardrail',
      rationale:
        'Synthesized from recent execution telemetry: injects explicit path-lease check and compile gate verification prior to edit handoff.',
      diff_text: `--- /dev/null\n+++ ~/.lingonberry/steering/${id}.md\n@@ -0,0 +1,5 @@\n+# Hermes Pre-Flight Guardrail\n+\n+- Enforce disjoint globs prior to fanout launch\n+- Break identical failure signature loops after 2 retries into \`gather\` diagnostics\n+- Escalate only when local gate fails after free-pool failover`,
      trigger_signature: `stall_timeout_${this.learningSettings.stall_timeout_s}s`,
    };
    this.hermesProposals.unshift(newProposal);
    if (newProposal.status === 'applied') {
      this.memoryNotes.unshift(
        `[${new Date().toISOString().slice(0, 16)}Z] hermes:auto — Applied steering patch ${newProposal.target_path}`
      );
    }
    return this.hermesProposals;
  }

  approveHermesProposal(id: string): SkillPatchProposal {
    const p = this.hermesProposals.find((x) => x.id === id);
    if (!p) throw new Error(`Proposal ${id} not found`);
    p.status = 'applied';
    this.memoryNotes.unshift(
      `[${new Date().toISOString().slice(0, 16)}Z] hermes:apply — Approved & wrote ~/.lingonberry/${p.target_path}`
    );
    return p;
  }

  rejectHermesProposal(id: string): SkillPatchProposal {
    const p = this.hermesProposals.find((x) => x.id === id);
    if (!p) throw new Error(`Proposal ${id} not found`);
    p.status = 'rejected';
    return p;
  }

  updateLearningSettings(patch: Partial<LearningSettings>): LearningSettings {
    this.learningSettings = {
      ...this.learningSettings,
      ...patch,
      owner_channel_ids: patch.owner_channel_ids
        ? patch.owner_channel_ids.map((s) => s.trim()).filter(Boolean)
        : this.learningSettings.owner_channel_ids,
    };
    return this.learningSettings;
  }

  getCriticalPath(graphId: string): CriticalPathSummary {
    const graph = this.graphs.find((g) => g.id === graphId);
    if (!graph) throw new Error(`Graph ${graphId} not found`);
    return computeCriticalPath(graph);
  }

  exportGraph(graphId: string, format: 'mermaid' | 'dot'): string {
    const graph = this.graphs.find((g) => g.id === graphId);
    if (!graph) throw new Error(`Graph ${graphId} not found`);
    return format === 'dot' ? exportGraphDot(graph) : exportGraphMermaid(graph);
  }

  private archivedColdRecords: ArchivedSkillRecord[] = [
    {
      id: 'arch-legacy-ecs-rollback',
      name: 'legacy-ecs-canary',
      original_path: '~/.claude/skills/legacy-ecs-canary',
      archive_path: '~/.lingonberry/archive/skills/legacy-ecs-canary-8b42f1c0',
      archived_at: new Date(Date.now() - 86400_000 * 3).toISOString(),
      sha256: '8b42f1c0e44a77b2',
      est_tokens: 780,
      bytes: 3120,
    },
  ];

  private staleSampleSkills = [
    {
      id: 'skill-legacy-deploy-playbook',
      name: 'legacy-deploy-playbook',
      path: '.claude/skills/legacy-deploy-playbook/SKILL.md',
      bytes: 4860,
      est_tokens: 1215,
      days_unused: 47,
      suggested_count: 4,
      read_count: 0,
      kind: 'stale_unused' as const,
      reason: 'Suggested 4x with 0 reads recorded (47 days old) — unbloat into cold archive.',
    },
    {
      id: 'skill-dup-debugger',
      name: 'duplicate-debugger',
      path: '~/.agent-skills/duplicate-debugger/SKILL.md',
      bytes: 2940,
      est_tokens: 735,
      days_unused: 34,
      suggested_count: 1,
      read_count: 0,
      kind: 'duplicate_trigger' as const,
      reason: "Duplicate asset name 'duplicate-debugger' across multiple vaults.",
    },
    {
      id: 'skill-verbose-release-checklist',
      name: 'verbose-release-checklist',
      path: '.claude/skills/verbose-release-checklist/SKILL.md',
      bytes: 5120,
      est_tokens: 1280,
      days_unused: 62,
      suggested_count: 0,
      read_count: 0,
      kind: 'stale_unused' as const,
      reason: '0 reads recorded; 62 days old (suggested 0x).',
    },
  ];

  getCheckReport(cwd = '.', task?: string): CheckReport {
    const activeStale = this.staleSampleSkills.filter(
      (s) => !this.archivedColdRecords.some((a) => a.name === s.name)
    );
    const bloatedAlwaysLoadedBytes = 5840;
    const staleCount = activeStale.filter((s) => s.kind === 'stale_unused').length;
    const dupCount = activeStale.filter((s) => s.kind === 'duplicate_trigger').length;
    const reclaimableBytes = activeStale.reduce((acc, s) => acc + s.bytes, 0);
    const reclaimableTokens = activeStale.reduce((acc, s) => acc + s.est_tokens, 0);

    const findings: CheckFinding[] = [
      {
        kind: 'bloated_config',
        severity: 'warn',
        name: 'AGENTS.md',
        path: `${cwd === '.' ? 'workspace' : cwd}/AGENTS.md`,
        bytes: bloatedAlwaysLoadedBytes,
        est_tokens: Math.round(bloatedAlwaysLoadedBytes / 4),
        days_unused: null,
        reason: `Always-loaded prompt file is ${bloatedAlwaysLoadedBytes} bytes (~${Math.round(
          bloatedAlwaysLoadedBytes / 4
        )} tokens); move detailed workflows into cold skills.`,
        suggested_action: 'Keep AGENTS.md under 4 KB and query workflows via `lingonberry brief "<task>"`.',
      },
      ...activeStale.map((s) => ({
        kind: s.kind,
        severity: 'warn',
        name: s.name,
        path: s.path,
        bytes: s.bytes,
        est_tokens: s.est_tokens,
        days_unused: s.days_unused,
        reason: s.reason,
        suggested_action: `lingonberry check --apply --archive ${s.name}`,
      })),
    ];

    const suggestedCommands: string[] = [];
    if (activeStale.length > 0) {
      const args = activeStale.map((s) => `--archive ${s.name}`).join(' ');
      suggestedCommands.push(`lingonberry check --apply ${args}`);
    }
    if (this.archivedColdRecords.length > 0) {
      suggestedCommands.push(`lingonberry check --restore ${this.archivedColdRecords[0].name}`);
    }

    const q = (task || '').trim();
    const brief = q
      ? {
          task: q,
          abstained: q.toLowerCase().includes('what time'),
          reranked: false,
          hits: q.toLowerCase().includes('what time')
            ? []
            : [
                {
                  id: 'skill-sys-debug',
                  kind: 'skill',
                  name: 'systematic-debugging',
                  one_line: 'Trace root cause and verify before changing code.',
                  path: '~/.agent-skills/systematic-debugging/SKILL.md',
                  why: 'fts:bm25+alias',
                  score: 4.86,
                },
              ],
          past_failures: [],
        }
      : null;

    return {
      scanned_path: cwd || '.',
      generated_at: new Date().toISOString(),
      summary: {
        always_loaded_bytes: bloatedAlwaysLoadedBytes,
        always_loaded_tokens: Math.round(bloatedAlwaysLoadedBytes / 4),
        active_skills_count: this.coldSkills.length + activeStale.length,
        cold_archive_count: this.archivedColdRecords.length,
        stale_count: staleCount,
        oversized_count: 1,
        duplicate_count: dupCount,
        reclaimable_bytes: reclaimableBytes,
        reclaimable_tokens: reclaimableTokens,
      },
      always_loaded_files: [
        {
          name: 'AGENTS.md',
          path: `${cwd === '.' ? 'workspace' : cwd}/AGENTS.md`,
          bytes: bloatedAlwaysLoadedBytes,
          est_tokens: Math.round(bloatedAlwaysLoadedBytes / 4),
          scope: 'workspace',
          bloated: true,
        },
        {
          name: 'CLAUDE.md',
          path: `${cwd === '.' ? 'workspace' : cwd}/CLAUDE.md`,
          bytes: 1420,
          est_tokens: 355,
          scope: 'workspace',
          bloated: false,
        },
      ],
      findings,
      skill_stats: activeStale.map((s) => ({
        id: s.id,
        name: s.name,
        kind: 'skill',
        source_kind: 'workspace',
        skill_path: s.path,
        est_tokens: s.est_tokens,
        bytes: s.bytes,
        suggested_count: s.suggested_count,
        read_count: s.read_count,
        last_used_at: null,
        days_since_use: s.days_unused,
        status: s.kind,
      })),
      archived: [...this.archivedColdRecords],
      suggested_commands: suggestedCommands,
      brief,
    };
  }

  archiveSkills(targets: string[], cwd = '.'): ArchiveApplyResult {
    const archived: ArchivedSkillRecord[] = [];
    const skipped: string[] = [];
    for (const target of targets) {
      const trimmed = target.trim();
      if (!trimmed) continue;
      const hit = this.staleSampleSkills.find(
        (s) => s.name === trimmed || s.id === trimmed
      );
      if (!hit || this.archivedColdRecords.some((a) => a.name === hit.name)) {
        skipped.push(trimmed);
        continue;
      }
      const rec: ArchivedSkillRecord = {
        id: hit.id,
        name: hit.name,
        original_path: hit.path,
        archive_path: `~/.lingonberry/archive/skills/${hit.name}-archived`,
        archived_at: new Date().toISOString(),
        sha256: deterministicSha256Hex(hit.name).slice(0, 16),
        est_tokens: hit.est_tokens,
        bytes: hit.bytes,
      };
      this.archivedColdRecords.unshift(rec);
      archived.push(rec);
    }
    return {
      ok: true,
      archived,
      skipped,
      report: this.getCheckReport(cwd),
    };
  }

  restoreArchivedSkill(name: string, cwd = '.'): RestoreSkillResult {
    const idx = this.archivedColdRecords.findIndex(
      (a) => a.name === name || a.id === name
    );
    if (idx < 0) {
      throw new Error(`Archived skill '${name}' not found`);
    }
    const [restored] = this.archivedColdRecords.splice(idx, 1);
    return {
      ok: true,
      restored,
      report: this.getCheckReport(cwd),
    };
  }
}

const sandbox = new StaticSandbox();
let detectedMode: 'live-api' | 'static-preview' | null = null;

const CORE_BASE = '';

async function fetchJson<T>(path: string, init?: RequestInit): Promise<T> {
  const res = await fetch(`${CORE_BASE}${path}`, {
    headers: { 'Content-Type': 'application/json' },
    ...init,
  });
  const contentType = res.headers.get('content-type') || '';
  if (!res.ok || !contentType.includes('application/json')) {
    throw new Error(`HTTP ${res.status}`);
  }
  return (await res.json()) as T;
}

export async function loadRouterState(): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    return sandbox.getState();
  }
  try {
    const [snapshot, discovery, receipts, selfConfig, capabilities, rpmCheck] = await Promise.all([
      fetchJson<Snapshot>('/api/snapshot'),
      fetchJson<DiscoverResponse>('/api/discover'),
      fetchJson<Receipt[]>('/api/receipts'),
      fetchJson<SelfConfigPlan>('/api/self-config'),
      fetchJson<CapabilitiesInfo>('/api/capabilities'),
      fetchJson<RpmCheckResult>('/api/rpm/check').catch(() => null),
    ]);
    detectedMode = 'live-api';
    return { mode: 'live-api', snapshot, discovery, receipts, selfConfig, capabilities, rpmCheck };
  } catch {
    if (typeof window !== 'undefined' && window.location.hash === '#popover') {
      throw new Error('core offline');
    }
    detectedMode = 'static-preview';
    return sandbox.getState();
  }
}

export async function dispatchTestRun(params: {
  prompt: string;
  caller: string;
  worker?: string;
  worktree?: boolean;
  sandbox_tier?: 'seatbelt' | 'docker';
  path_globs?: string[];
  simulate_fault?: 'none' | '429' | 'truncated' | 'gate-escalate';
  live_api?: boolean;
}): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.runPrompt(
      params.prompt,
      params.caller,
      params.worker,
      params.worktree ?? true,
      params.simulate_fault ?? 'none',
      null,
      params.sandbox_tier ?? 'seatbelt',
      null,
      params.path_globs ?? ['core/src/**']
    );
    return sandbox.getState();
  }
  await fetchJson('/api/run', { method: 'POST', body: JSON.stringify(params) });
  return loadRouterState();
}

export async function dispatchFanoutRun(params: {
  prompt: string;
  caller: string;
  worktree?: boolean;
}): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.runFanout(params.prompt, params.caller, params.worktree ?? true);
    return sandbox.getState();
  }
  await fetchJson('/api/fanout', { method: 'POST', body: JSON.stringify(params) });
  return loadRouterState();
}

export async function dispatchSwarmBatch(count: number): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.dispatchSwarmBatch(count);
    return sandbox.getState();
  }
  const prompts = Array.from({ length: Math.min(count, 12) }, (_, i) => `Swarm wave task ${i + 1}`);
  await fetchJson('/api/fanout', {
    method: 'POST',
    body: JSON.stringify({ prompt: prompts.join(' | '), caller: 'swarm', worktree: true }),
  });
  return loadRouterState();
}

export async function triggerGateEscalation(prompt: string): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.runPrompt(
      prompt,
      'cli:mac',
      'pi:KILO_FREE',
      true,
      'gate-escalate',
      null,
      'seatbelt',
      null,
      ['core/src/agents.rs']
    );
    return sandbox.getState();
  }
  await fetchJson('/api/run', {
    method: 'POST',
    body: JSON.stringify({ prompt, caller: 'cli:mac', worktree: true }),
  });
  return loadRouterState();
}

export async function setSimulatedPressure(
  level: 'normal' | 'warn' | 'critical'
): Promise<RouterRuntimeState> {
  sandbox.setSimulatedPressure(level);
  return sandbox.getState();
}

export async function setMenuBarIdlePreview(): Promise<RouterRuntimeState> {
  sandbox.setIdlePreview();
  return sandbox.getState();
}

export async function createKiroSpec(params: {
  title: string;
  goal: string;
  allowed_path_globs: string[];
  gate_cmd: string;
  sandbox_tier: 'seatbelt' | 'docker';
  max_budget_usd: number;
}): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.createKiroSpec(params);
    return sandbox.getState();
  }
  await fetchJson('/api/specs', { method: 'POST', body: JSON.stringify(params) });
  return loadRouterState();
}

export async function approveKiroSpec(specId: string): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.approveKiroSpec(specId);
    return sandbox.getState();
  }
  await fetchJson(`/api/specs/${encodeURIComponent(specId)}/approve`, { method: 'POST' });
  return loadRouterState();
}

export async function runApprovedSpec(specId: string): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.runApprovedSpec(specId);
    return sandbox.getState();
  }
  await fetchJson(`/api/specs/${encodeURIComponent(specId)}/run`, { method: 'POST' });
  return loadRouterState();
}

export async function toggleChannelBridge(id: string): Promise<RouterRuntimeState> {
  sandbox.toggleChannelBridge(id);
  return sandbox.getState();
}

export async function appendMemoryNote(note: string): Promise<RouterRuntimeState> {
  sandbox.appendMemoryNote(note);
  return sandbox.getState();
}

export async function routeDryRun(params: {
  prompt: string;
  caller: string;
  phase?: string;
  worktree?: boolean;
}): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.runPrompt(params.prompt, params.caller, undefined, params.worktree ?? true);
    return sandbox.getState();
  }
  await fetchJson('/api/route', { method: 'POST', body: JSON.stringify(params) });
  return loadRouterState();
}

export async function killWorkerPid(pid: number): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.killPid(pid);
    return sandbox.getState();
  }
  await fetchJson(`/api/kill/${pid}`, { method: 'POST' });
  return loadRouterState();
}

export async function killCronPid(pid: number): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.killCronPid(pid);
    return sandbox.getState();
  }
  await fetchJson(`/api/jobs/kill/${pid}`, { method: 'POST' });
  return loadRouterState();
}

export async function resetKeyCooldown(name: string): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.resetKey(name);
    return sandbox.getState();
  }
  await fetchJson(`/api/keys/${encodeURIComponent(name)}/reset`, { method: 'POST' });
  return loadRouterState();
}

export async function setProviderRpm(target: string, rpm: number): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.setRpmLimit(target, rpm);
    return sandbox.getState();
  }
  await fetchJson(`/api/keys/${encodeURIComponent(target)}/rpm`, {
    method: 'POST',
    body: JSON.stringify({ rpm }),
  });
  return loadRouterState();
}

export async function toggleCronJob(name: string): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.toggleJob(name);
    return sandbox.getState();
  }
  await fetchJson(`/api/jobs/${encodeURIComponent(name)}/toggle`, { method: 'POST' });
  return loadRouterState();
}

export async function toggleCronWatchdog(name: string): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.toggleWatchdog(name);
    return sandbox.getState();
  }
  await fetchJson(`/api/jobs/${encodeURIComponent(name)}/watchdog`, { method: 'POST' });
  return loadRouterState();
}

export async function healCronJob(name: string): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.healJob(name);
    return sandbox.getState();
  }
  await fetchJson(`/api/jobs/${encodeURIComponent(name)}/heal`, { method: 'POST' });
  return loadRouterState();
}

export async function simulateCronCrash(name: string): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.simulateCrash(name);
    return sandbox.getState();
  }
  await fetchJson(`/api/jobs/${encodeURIComponent(name)}/simulate-crash`, { method: 'POST' });
  return loadRouterState();
}

export async function triggerCronJob(name: string): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.runJob(name);
    return sandbox.getState();
  }
  await fetchJson(`/api/jobs/${encodeURIComponent(name)}/run`, { method: 'POST' });
  return loadRouterState();
}

export async function createCronJob(params: {
  name: string;
  every_s: number;
  schedule?: string;
  command?: string;
  prompt: string;
  auto_restart?: boolean;
}): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.addJob(params);
    return sandbox.getState();
  }
  await fetchJson('/api/jobs', { method: 'POST', body: JSON.stringify(params) });
  return loadRouterState();
}

export async function rescanCronJobs(): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    return sandbox.getState();
  }
  await fetchJson('/api/jobs/rescan', { method: 'POST' });
  return loadRouterState();
}

export async function applySelfConfigTargets(targets: string[]): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.applySelfConfig(targets);
    return sandbox.getState();
  }
  await fetchJson('/api/self-config/apply', {
    method: 'POST',
    body: JSON.stringify({ targets }),
  });
  return loadRouterState();
}

export async function triggerRescan(): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    return sandbox.getState();
  }
  await fetchJson('/api/rescan', { method: 'POST' });
  return loadRouterState();
}

export async function createGraphSpec(params: {
  name: string;
  description: string;
  max_global_iterations?: number;
  nodes: GraphNode[];
  edges: GraphEdge[];
}): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.createGraphSpec(params);
    return sandbox.getState();
  }
  await fetchJson('/api/graphs', { method: 'POST', body: JSON.stringify(params) });
  return loadRouterState();
}

export async function runGraphSpec(graphId: string): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.runGraphSpec(graphId);
    return sandbox.getState();
  }
  await fetchJson(`/api/graphs/${encodeURIComponent(graphId)}/run`, { method: 'POST' });
  return loadRouterState();
}

export async function resumeGraphExecution(
  graphId: string,
  executionId: string,
  action: 'approve' | 'reject',
  note?: string
): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.resumeGraphExecution(graphId, executionId, action, note);
    return sandbox.getState();
  }
  await fetchJson(`/api/graphs/${encodeURIComponent(graphId)}/resume`, {
    method: 'POST',
    body: JSON.stringify({ execution_id: executionId, action, note }),
  });
  return loadRouterState();
}

export async function checkRpmHeadroom(provider = 'all'): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    const state = sandbox.getState();
    state.rpmCheck = sandbox.checkRpmHeadroom(provider);
    return state;
  }
  const res = await fetchJson<RpmCheckResult>('/api/rpm/check', {
    method: 'POST',
    body: JSON.stringify({ provider }),
  });
  const state = await loadRouterState();
  state.rpmCheck = res;
  return state;
}

export async function simulate429Rotation(provider = 'all'): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    const rpmCheck = sandbox.simulate429Rotation(provider);
    const state = sandbox.getState();
    state.rpmCheck = rpmCheck;
    return state;
  }
  return checkRpmHeadroom(provider);
}

export async function fetchDoctor(cwd?: string, strict = false): Promise<DoctorReport> {
  if (detectedMode === 'static-preview') {
    return sandbox.getDoctorReport(cwd);
  }
  const params = new URLSearchParams();
  if (cwd) params.set('cwd', cwd);
  if (strict) params.set('strict', '1');
  const qs = params.toString();
  return fetchJson<DoctorReport>(`/api/doctor${qs ? `?${qs}` : ''}`);
}

export async function searchSkills(
  query: string,
  limit = 15
): Promise<{ query: string; total_indexed: number; results: SkillIndexEntry[] }> {
  if (detectedMode === 'static-preview') {
    return sandbox.searchColdSkills(query, limit);
  }
  const params = new URLSearchParams({ q: query, limit: String(limit) });
  return fetchJson(`/api/skills/search?${params.toString()}`);
}

export async function readSkill(id: string): Promise<SkillDocument> {
  if (detectedMode === 'static-preview') {
    const doc = sandbox.readColdSkill(id);
    if (!doc) throw new Error('Skill not found');
    return doc;
  }
  const res = await fetchJson<{ ok: boolean; document: SkillDocument }>(
    `/api/skills/read?id=${encodeURIComponent(id)}`
  );
  return res.document;
}

export async function reindexSkills(cwd?: string): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    return sandbox.getState();
  }
  const qs = cwd ? `?cwd=${encodeURIComponent(cwd)}` : '';
  await fetchJson(`/api/skills/reindex${qs}`, { method: 'POST' });
  return loadRouterState();
}

export async function updateSkillVaults(
  paths: string[]
): Promise<{ state: RouterRuntimeState; skill_vault_paths: string[] }> {
  if (detectedMode === 'static-preview') {
    const updated = sandbox.updateVaultPaths(paths);
    return { state: sandbox.getState(), skill_vault_paths: updated };
  }
  const res = await fetchJson<{ skill_vault_paths: string[] }>('/api/skills/vaults', {
    method: 'POST',
    body: JSON.stringify({ paths }),
  });
  return { state: await loadRouterState(), skill_vault_paths: res.skill_vault_paths };
}

export function getDefaultSkillVaults(): string[] {
  return sandbox.getSkillVaultPaths();
}

export async function fetchPrompts(
  category?: string,
  query?: string,
  cwd?: string
): Promise<PromptTemplate[]> {
  if (detectedMode === 'static-preview') {
    return sandbox.listPrompts(category, query);
  }
  const params = new URLSearchParams();
  if (category && category !== 'all') params.set('category', category);
  if (query) params.set('q', query);
  if (cwd) params.set('cwd', cwd);
  const qs = params.toString();
  const res = await fetchJson<{ prompts: PromptTemplate[] }>(`/api/prompts${qs ? `?${qs}` : ''}`);
  return res.prompts;
}

export async function renderPrompt(
  id: string,
  variables: Record<string, string>,
  cwd?: string
): Promise<RenderedPrompt> {
  if (detectedMode === 'static-preview') {
    return sandbox.renderPromptTemplate(id, variables);
  }
  const res = await fetchJson<{ ok: boolean; rendered: RenderedPrompt }>('/api/prompts/render', {
    method: 'POST',
    body: JSON.stringify({ id, variables, cwd }),
  });
  return res.rendered;
}

export async function fetchTrustedWorkspaces(cwd?: string): Promise<TrustedWorkspace[]> {
  if (detectedMode === 'static-preview') {
    return sandbox.getState().snapshot.trusted_workspaces ?? [];
  }
  const qs = cwd ? `?cwd=${encodeURIComponent(cwd)}` : '';
  const res = await fetchJson<{ workspaces: TrustedWorkspace[] }>(`/api/workspaces/trust${qs}`);
  return res.workspaces;
}

export async function trustWorkspace(
  path: string,
  profiles: string[]
): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.trustWorkspaceDir(path, profiles);
    return sandbox.getState();
  }
  await fetchJson('/api/workspaces/trust', {
    method: 'POST',
    body: JSON.stringify({ path, profiles }),
  });
  return loadRouterState();
}

export async function revokeWorkspaceTrust(path: string): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.revokeWorkspaceTrust(path);
    return sandbox.getState();
  }
  await fetchJson('/api/workspaces/trust', {
    method: 'DELETE',
    body: JSON.stringify({ path }),
  });
  return loadRouterState();
}

export async function runHygieneSweep(vacuum = false): Promise<HygieneReport> {
  if (detectedMode === 'static-preview') {
    return sandbox.runHygieneSweep(vacuum);
  }
  const res = await fetchJson<{ ok: boolean; report: Record<string, unknown> }>('/api/hygiene/run', {
    method: 'POST',
    body: JSON.stringify({ vacuum, dedup_memory: true }),
  });
  const r = res.report ?? {};
  return {
    pruned_runs: Number(r.pruned_runs ?? r.deleted_runs ?? 0),
    pruned_receipts: Number(r.pruned_receipts ?? r.deleted_receipts ?? 0),
    pruned_worktrees: Number(r.pruned_worktrees ?? r.worktrees_removed ?? 0),
    deduped_memory_lines: Number(r.deduped_memory_lines ?? r.memory_hashes_tracked ?? 0),
    vacuumed: Boolean(r.vacuumed ?? vacuum),
    ran_at: String(r.ran_at ?? new Date().toISOString()),
  };
}

export async function fetchStatusHeartbeat(): Promise<StatusHeartbeat> {
  if (detectedMode === 'static-preview') {
    const s = sandbox.getState().snapshot;
    return {
      ts: s.ts,
      running: s.overview.running,
      live_workers: s.overview.live_workers,
      completed_24h: s.overview.completed_24h,
      failed_24h: s.overview.failed_24h,
      waiting_checkpoints: (s.graph_executions ?? []).filter((e) => e.status === 'waiting_human').length,
      pending_tickets: s.overnight?.tickets.length ?? 0,
      pending_proposals: s.hermes?.pending_proposals ?? 0,
      rpm_used_total: Object.values(s.watchdog?.provider_rpm_used ?? {}).reduce((a, b) => a + b, 0),
      ram_used_pct: s.watchdog?.ram_used_pct ?? 54.2,
      rss_mb: 24,
    };
  }
  return fetchJson<StatusHeartbeat>('/api/status');
}

export async function getGraphCriticalPath(graphId: string): Promise<CriticalPathSummary> {
  if (detectedMode === 'static-preview') {
    return sandbox.getCriticalPath(graphId);
  }
  return fetchJson<CriticalPathSummary>(`/api/graphs/${encodeURIComponent(graphId)}/critical-path`);
}

export async function exportGraphFormat(
  graphId: string,
  format: 'mermaid' | 'dot'
): Promise<{ graph_id: string; format: string; content: string }> {
  if (detectedMode === 'static-preview') {
    return { graph_id: graphId, format, content: sandbox.exportGraph(graphId, format) };
  }
  return fetchJson(`/api/graphs/${encodeURIComponent(graphId)}/export?format=${format}`);
}

export async function runChopEval(liveApi = false): Promise<ChopEvalReport> {
  if (detectedMode === 'static-preview') {
    return runLocalChopEval(false);
  }
  return fetchJson<ChopEvalReport>('/api/eval/chop', {
    method: 'POST',
    body: JSON.stringify({ live_api: liveApi }),
  });
}

export async function fetchHermesStatus(): Promise<HermesLearningSummary> {
  if (detectedMode === 'static-preview') {
    return sandbox.getState().snapshot.hermes!;
  }
  return fetchJson<HermesLearningSummary>('/api/hermes/status');
}

export async function proposeHermesFromFailures(): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.proposeHermesFromFailures();
    return sandbox.getState();
  }
  await fetchJson('/api/hermes/propose', { method: 'POST' });
  return loadRouterState();
}

export async function approveHermesProposal(id: string): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.approveHermesProposal(id);
    return sandbox.getState();
  }
  await fetchJson(`/api/hermes/proposals/${encodeURIComponent(id)}/approve`, { method: 'POST' });
  return loadRouterState();
}

export async function rejectHermesProposal(id: string): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.rejectHermesProposal(id);
    return sandbox.getState();
  }
  await fetchJson(`/api/hermes/proposals/${encodeURIComponent(id)}/reject`, { method: 'POST' });
  return loadRouterState();
}

export async function updateLearningSettings(
  patch: Partial<LearningSettings>
): Promise<RouterRuntimeState> {
  if (detectedMode === 'static-preview') {
    sandbox.updateLearningSettings(patch);
    return sandbox.getState();
  }
  await fetchJson('/api/settings/learning', {
    method: 'POST',
    body: JSON.stringify(patch),
  });
  return loadRouterState();
}

export async function fetchCheckReport(
  cwd = '.',
  task?: string,
  staleDays = 30
): Promise<CheckReport> {
  if (detectedMode === 'static-preview') {
    return sandbox.getCheckReport(cwd, task);
  }
  const params = new URLSearchParams({ stale_days: String(staleDays) });
  if (cwd.trim()) params.set('cwd', cwd.trim());
  if (task?.trim()) params.set('task', task.trim());
  return fetchJson<CheckReport>(`/api/check?${params.toString()}`);
}

export async function archiveSkillsToVault(
  targets: string[],
  cwd = '.'
): Promise<ArchiveApplyResult> {
  if (detectedMode === 'static-preview') {
    return sandbox.archiveSkills(targets, cwd);
  }
  return fetchJson<ArchiveApplyResult>('/api/check/archive', {
    method: 'POST',
    body: JSON.stringify({ targets, cwd }),
  });
}

export async function restoreArchivedSkill(
  name: string,
  cwd = '.'
): Promise<RestoreSkillResult> {
  if (detectedMode === 'static-preview') {
    return sandbox.restoreArchivedSkill(name, cwd);
  }
  return fetchJson<RestoreSkillResult>('/api/check/restore', {
    method: 'POST',
    body: JSON.stringify({ name, cwd }),
  });
}

export { validateGraphCycles };

