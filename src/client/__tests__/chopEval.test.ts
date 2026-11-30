import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
  BENCHMARK_CORPUS,
  chopPromptStructurally,
  classifyDevelopmentStage,
  computeCriticalPath,
  countPathGlobOverlaps,
  exportGraphDot,
  exportGraphMermaid,
  globsOverlap,
  runChopEval as runChopEvalLocal,
  shouldAutoPromote,
  validateGraphCycles,
} from '../lib/chopEval';
import {
  approveHermesProposal,
  exportGraphFormat,
  fetchHermesStatus,
  fetchStatusHeartbeat,
  getGraphCriticalPath,
  loadRouterState,
  proposeHermesFromFailures,
  rejectHermesProposal,
  runChopEval,
  updateLearningSettings,
} from '../lib/routerClient';

describe('chopEval cognitive modes, DAG chopper, CPM, and benchmark', () => {
  it('classifies development stages accurately and activates the loop-breaker on repeated failures', () => {
    const decide = classifyDevelopmentStage('Deploy build and merge PR to main');
    expect(decide.mode).toBe('decide');

    const gather = classifyDevelopmentStage('Explain how NIM routes keys cleanly');
    expect(gather.mode).toBe('gather');

    const plan = classifyDevelopmentStage('Design architecture plan for FTS5 storage');
    expect(plan.mode).toBe('plan');

    const monitor = classifyDevelopmentStage('Watch cron health telemetry every minute');
    expect(monitor.mode).toBe('monitor');

    const loopBreaker = classifyDevelopmentStage('Fix failing parser in core/src/agents.rs', {
      recentFailuresOnTargets: 2,
    });
    expect(loopBreaker.mode).toBe('gather');
    expect(loopBreaker.signals.rationale.toLowerCase()).toContain('loop-breaker');
  });

  it('auto-promotes multi-part prompts while keeping read-only gather prompts single-shot', () => {
    const multi =
      '1. Update core/src/server.rs with /api/status; 2. Update src/client/App.tsx; 3. Run cargo test';
    const { mode: multiMode, signals: multiSignals } = classifyDevelopmentStage(multi, {
      complexityTier: 'complex',
    });
    expect(shouldAutoPromote(multi, multiMode, multiSignals, 'complex')).toBe(true);

    const readOnly = 'Explain how lingonberry rotates NIM API keys; summarize 429 cooldown logic';
    const { mode: gatherMode, signals: gatherSignals } = classifyDevelopmentStage(readOnly, {
      complexityTier: 'simple',
    });
    expect(gatherMode).toBe('gather');
    expect(shouldAutoPromote(readOnly, gatherMode, gatherSignals, 'simple')).toBe(false);
  });

  it('constructs a valid disjoint-glob DAG with Plan, Parallel Branches, and Verify Gate', () => {
    const prompt =
      '1. Add CPM critical path in core/src/graph_builder.rs; 2. Add UI strip in src/client/components/GraphBuilderPanel.tsx; 3. Document in docs/GRAPH_ENGINEERING_FINDINGS.md';
    const dag = chopPromptStructurally(prompt, 4);
    expect(dag).not.toBeNull();

    const graph = dag!;
    expect(graph.nodes.some((n) => n.cognitive_mode === 'plan')).toBe(true);
    expect(graph.nodes.some((n) => n.kind === 'gate')).toBe(true);
    const executeBranches = graph.nodes.filter(
      (n) => n.kind === 'agent' && n.cognitive_mode === 'execute'
    );
    expect(executeBranches.length).toBeGreaterThanOrEqual(2);
    expect(countPathGlobOverlaps(graph.nodes)).toBe(0);
    expect(() => validateGraphCycles(graph.nodes, graph.edges)).not.toThrow();

    const cp = computeCriticalPath(graph);
    expect(cp.wave_count).toBeGreaterThanOrEqual(3);
    expect(cp.total_est_ms).toBeGreaterThan(0);
    expect(cp.critical_node_ids.length).toBeGreaterThanOrEqual(2);

    const mermaid = exportGraphMermaid(graph);
    expect(mermaid).toContain('flowchart LR');
    expect(mermaid).toContain('classDef critical');

    const dot = exportGraphDot(graph);
    expect(dot).toContain('digraph');
    expect(dot).toContain('rankdir=LR');
  });

  it('detects nested prefix and wildcard glob overlaps accurately', () => {
    expect(globsOverlap('core/**', 'core/src/**')).toBe(true);
    expect(globsOverlap('core/src/**', 'core/**')).toBe(true);
    expect(globsOverlap('core/Cargo.toml', 'core/**')).toBe(true);
    expect(globsOverlap('**', 'src/**')).toBe(true);
    expect(globsOverlap('core/**', 'src/**')).toBe(false);
    expect(globsOverlap('scripts/build.sh', 'scripts/test.sh')).toBe(false);
  });

  it('evaluates the 20-prompt corpus and validates structural chopping as the default', () => {
    expect(BENCHMARK_CORPUS).toHaveLength(20);
    const report = runChopEvalLocal(false);
    expect(report.cases).toHaveLength(20);
    expect(report.recommended_default).toBe('structural');

    const singleShot = report.strategies.find((s) => s.strategy === 'single_shot')!;
    const structural = report.strategies.find((s) => s.strategy === 'structural')!;
    expect(singleShot).toBeDefined();
    expect(structural).toBeDefined();

    expect(structural.path_lease_overlap_rate).toBe(0);
    expect(structural.valid_dag_rate).toBe(1);
    expect(structural.total_tokens).toBe(0);
    expect(structural.gate_pass_rate).toBeGreaterThanOrEqual(singleShot.gate_pass_rate);
    expect(structural.avg_makespan_ms).toBeLessThan(singleShot.avg_makespan_ms);
  });
});

describe('routerClient Hermes learning loop, settings, and graph metrics (static-preview)', () => {
  beforeEach(() => {
    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new Error('offline')));
  });

  it('supports heartbeat, CPM critical path, Mermaid/DOT export, and 20-prompt eval via routerClient', async () => {
    const initial = await loadRouterState();
    const graphId = initial.snapshot.graphs?.[0]?.id;
    expect(graphId).toBeDefined();

    const heartbeat = await fetchStatusHeartbeat();
    expect(heartbeat.rss_mb).toBeLessThan(30);
    expect(heartbeat.completed_24h).toBeGreaterThanOrEqual(1);

    const cp = await getGraphCriticalPath(graphId!);
    expect(cp.graph_id).toBe(graphId);
    expect(cp.total_est_ms).toBeGreaterThan(0);

    const mmd = await exportGraphFormat(graphId!, 'mermaid');
    expect(mmd.content).toContain('flowchart LR');

    const dot = await exportGraphFormat(graphId!, 'dot');
    expect(dot.content).toContain('digraph');

    const evalReport = await runChopEval(false);
    expect(evalReport.cases).toHaveLength(20);
    expect(evalReport.recommended_default).toBe('structural');
  });

  it('proposes, approves/rejects Hermes skill patches and updates learning + owner allowlist settings', async () => {
    await loadRouterState();
    const beforeHermes = await fetchHermesStatus();
    const beforePending = beforeHermes.pending_proposals;
    const beforeApplied = beforeHermes.applied_proposals;

    const afterPropose = await proposeHermesFromFailures();
    const hermesAfterPropose = afterPropose.snapshot.hermes!;
    expect(hermesAfterPropose.pending_proposals).toBe(beforePending + 1);

    const newestPending = hermesAfterPropose.proposals.find((p) => p.status === 'pending')!;
    expect(newestPending).toBeDefined();

    const afterApprove = await approveHermesProposal(newestPending.id);
    const hermesAfterApprove = afterApprove.snapshot.hermes!;
    expect(hermesAfterApprove.pending_proposals).toBe(beforePending);
    expect(hermesAfterApprove.applied_proposals).toBe(beforeApplied + 1);

    const anotherPropose = await proposeHermesFromFailures();
    const secondPending = anotherPropose.snapshot.hermes!.proposals.find(
      (p) => p.status === 'pending'
    )!;
    const afterReject = await rejectHermesProposal(secondPending.id);
    expect(
      afterReject.snapshot.hermes!.proposals.find((p) => p.id === secondPending.id)?.status
    ).toBe('rejected');

    const afterSettings = await updateLearningSettings({
      stall_timeout_s: 90,
      owner_channel_ids: ['tg:999', 'slack:C0123'],
    });
    expect(afterSettings.snapshot.learning_settings?.stall_timeout_s).toBe(90);
    expect(afterSettings.snapshot.learning_settings?.owner_channel_ids).toEqual([
      'tg:999',
      'slack:C0123',
    ]);
  });
});
