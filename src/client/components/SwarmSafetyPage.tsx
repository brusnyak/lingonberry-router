import React, { useState } from 'react';
import { CheckCircle2, Cpu, Layers, Play, Shield, Sparkles, XCircle } from 'lucide-react';
import type { RouterRuntimeState } from '../lib/routerClient';
import type { ChopEvalReport, GraphEdge, GraphNode, LearningSettings } from '../../types';
import { GraphBuilderPanel } from './GraphBuilderPanel';
import { OrchestrationGraph } from './OrchestrationGraph';
import { RpmKeyPoolPanel } from './RpmKeyPoolPanel';

interface SwarmSafetyPageProps {
  state: RouterRuntimeState;
  busy: boolean;
  onDispatchSwarm: (count: number) => Promise<void> | void;
  onSetPressure: (level: 'normal' | 'warn' | 'critical') => Promise<void> | void;
  onTriggerEscalation: (prompt: string) => Promise<void> | void;
  onKillWorker: (pid: number) => Promise<void> | void;
  onCreateGraph: (params: {
    name: string;
    description: string;
    max_global_iterations?: number;
    nodes: GraphNode[];
    edges: GraphEdge[];
  }) => Promise<void> | void;
  onRunGraph: (graphId: string) => Promise<void> | void;
  onResumeGraph: (
    graphId: string,
    executionId: string,
    action: 'approve' | 'reject',
    note?: string
  ) => Promise<void> | void;
  onCheckRpm: (provider?: string) => Promise<void> | void;
  onSimulate429: (provider?: string) => Promise<void> | void;
  onResetKey: (name: string) => Promise<void> | void;
  onAdjustProviderRpm: (provider: string, nextRpm: number) => Promise<void> | void;
  onRunChopEval?: () => Promise<ChopEvalReport>;
  onProposeHermes?: () => Promise<void> | void;
  onApproveProposal?: (id: string) => Promise<void> | void;
  onRejectProposal?: (id: string) => Promise<void> | void;
  onUpdateLearningSettings?: (patch: Partial<LearningSettings>) => Promise<void> | void;
}

export const SwarmSafetyPage: React.FC<SwarmSafetyPageProps> = ({
  state,
  busy,
  onDispatchSwarm,
  onSetPressure,
  onTriggerEscalation,
  onKillWorker,
  onCreateGraph,
  onRunGraph,
  onResumeGraph,
  onCheckRpm,
  onSimulate429,
  onResetKey,
  onAdjustProviderRpm,
  onRunChopEval,
  onProposeHermes,
  onApproveProposal,
  onRejectProposal,
  onUpdateLearningSettings,
}) => {
  const [selectedSessionId, setSelectedSessionId] = useState<string | null>(null);
  const snap = state.snapshot;
  const watchdog = snap.watchdog;
  const swarm = snap.swarm;
  const sandbox = snap.sandbox;
  const hermes = snap.hermes;
  const learning = snap.learning_settings;
  const [stallTimeoutDraft, setStallTimeoutDraft] = useState<string>(
    String(learning?.stall_timeout_s ?? 120)
  );
  const pressure = watchdog?.memory_pressure ?? 'normal';

  return (
    <div className="space-y-10 pb-16">
      {/* Header */}
      <div className="flex flex-col md:flex-row md:items-end justify-between gap-4 border-b border-zinc-200 dark:border-zinc-800 pb-6">
        <div className="space-y-1.5">
          <div className="text-xs font-mono text-indigo-600 dark:text-indigo-400 font-medium">
            Swarm Coordinator · Watchdog · Tiered Sandbox
          </div>
          <h1 className="text-2xl sm:text-3xl font-semibold text-zinc-950 dark:text-white tracking-tight [text-wrap:balance]">
            50-Agent Swarm &amp; System Protection
          </h1>
          <p className="text-[13.5px] text-zinc-600 dark:text-zinc-400 max-w-xl">
            Isolated git worktrees, non-overlapping file leases, serial merges, and RAM/Disk/RPM
            watchdogs.
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2 font-mono text-xs shrink-0">
          {[12, 24, 50].map((count) => (
            <button
              key={count}
              type="button"
              disabled={busy}
              onClick={() => void onDispatchSwarm(count)}
              className={`px-3.5 py-2 rounded-lg border transition-colors whitespace-nowrap shrink-0 inline-flex items-center gap-1.5 ${
                count === 50
                  ? 'bg-zinc-950 hover:bg-zinc-800 dark:bg-zinc-100 dark:hover:bg-white text-white dark:text-zinc-950 border-transparent font-semibold'
                  : 'bg-white dark:bg-[#111114] text-zinc-800 dark:text-zinc-200 border-zinc-200 dark:border-zinc-700 hover:bg-zinc-50 dark:hover:bg-zinc-800'
              }`}
            >
              <Play className="w-3 h-3" />
              <span>{count}-Task Swarm</span>
            </button>
          ))}
        </div>
      </div>

      {/* Watchdog KPI Row & Fault Injection */}
      <section className="rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] overflow-hidden">
        <div className="px-6 py-4 border-b border-zinc-200 dark:border-zinc-800 flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2">
            <Cpu className="w-4 h-4 text-indigo-600 dark:text-indigo-400" />
            <h2 className="text-sm font-semibold text-zinc-950 dark:text-white">
              Host RAM, Disk &amp; Burst Watchdog
            </h2>
          </div>

          <div className="flex flex-wrap items-center gap-1.5 font-mono text-[11px]">
            <span className="text-zinc-500 dark:text-zinc-400 mr-1">Pressure:</span>
            {(
              [
                { id: 'normal', label: 'Normal (54%)' },
                { id: 'warn', label: 'Warn (82%)' },
                { id: 'critical', label: 'Critical Pause (92%)' },
              ] as const
            ).map((btn) => (
              <button
                key={btn.id}
                type="button"
                disabled={busy}
                onClick={() => void onSetPressure(btn.id)}
                className={`px-2.5 py-1 rounded-md border transition-colors whitespace-nowrap shrink-0 ${
                  pressure === btn.id
                    ? btn.id === 'critical'
                      ? 'bg-red-600 text-white border-red-600'
                      : btn.id === 'warn'
                        ? 'bg-amber-500 text-zinc-950 border-amber-500 font-semibold'
                        : 'bg-zinc-950 dark:bg-zinc-100 text-white dark:text-zinc-950 border-transparent font-semibold'
                    : 'bg-zinc-50 dark:bg-[#09090B] text-zinc-600 dark:text-zinc-300 border-zinc-200 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800'
                }`}
              >
                {btn.label}
              </button>
            ))}
          </div>
        </div>

        {watchdog?.paused_reason && (
          <div className="px-6 py-3 bg-red-50 dark:bg-red-950/40 border-b border-red-200 dark:border-red-900/50 text-xs font-mono text-red-700 dark:text-red-300">
            Spawn Gate Paused: {watchdog.paused_reason}
          </div>
        )}

        <div className="grid grid-cols-2 sm:grid-cols-5 divide-y sm:divide-y-0 sm:divide-x divide-zinc-200 dark:divide-zinc-800 font-mono tabular-nums">
          <div className="p-5">
            <div className="text-[11px] text-zinc-500 dark:text-zinc-400">Semaphore Cap</div>
            <div className="text-xl font-semibold text-zinc-950 dark:text-white mt-1">
              {swarm?.active_workers ?? 0} / {watchdog?.max_concurrent_workers ?? 8}
            </div>
            <div className="text-[11px] text-zinc-400 dark:text-zinc-500 mt-0.5">
              {swarm?.queued_count ?? 0} queued
            </div>
          </div>

          <div className="p-5">
            <div className="text-[11px] text-zinc-500 dark:text-zinc-400">Memory Pressure</div>
            <div
              className={`text-xl font-semibold mt-1 ${
                pressure === 'critical'
                  ? 'text-red-600 dark:text-red-400'
                  : pressure === 'warn'
                    ? 'text-amber-600 dark:text-amber-400'
                    : 'text-emerald-600 dark:text-emerald-400'
              }`}
            >
              {watchdog ? `${watchdog.ram_used_pct.toFixed(1)}%` : '54.2%'}
            </div>
            <div className="text-[11px] text-zinc-400 dark:text-zinc-500 mt-0.5">
              {pressure} · 1536MB cap
            </div>
          </div>

          <div className="p-5">
            <div className="text-[11px] text-zinc-500 dark:text-zinc-400">APFS Free Disk</div>
            <div className="text-xl font-semibold text-zinc-950 dark:text-white mt-1">
              {watchdog ? `${watchdog.free_disk_gb.toFixed(1)} GB` : '325.6 GB'}
            </div>
            <div className="text-[11px] text-zinc-400 dark:text-zinc-500 mt-0.5">
              Pauses &lt; 5 GB
            </div>
          </div>

          <div className="p-5">
            <div className="text-[11px] text-zinc-500 dark:text-zinc-400">5h Sub Burst</div>
            <div className="text-xl font-semibold text-zinc-950 dark:text-white mt-1">
              {watchdog
                ? `${watchdog.subscription_burst_used} / ${watchdog.subscription_burst_cap}`
                : '2 / 45'}
            </div>
            <div className="text-[11px] text-zinc-400 dark:text-zinc-500 mt-0.5">
              Claude · Codex guard
            </div>
          </div>

          <div className="p-5">
            <div className="text-[11px] text-zinc-500 dark:text-zinc-400">Sandbox Engines</div>
            <div className="text-xl font-semibold text-zinc-950 dark:text-white mt-1">
              {sandbox?.seatbelt_available && sandbox?.docker_available ? '2 Active' : '1 Active'}
            </div>
            <div className="text-[11px] text-zinc-400 dark:text-zinc-500 mt-0.5">
              Seatbelt · {sandbox?.docker_runtime ?? 'Docker'}
            </div>
          </div>
        </div>
      </section>

      {/* Live Caller -> Router -> Worker Topology + GraphBuilder DAG + LRU/RPM Key Pool */}
      <OrchestrationGraph
        workers={snap.workers}
        workersLive={snap.workers_live}
        sessions={snap.sessions}
        dispatchEvents={snap.dispatch_events ?? []}
        activeSessionId={selectedSessionId}
        onSelectSession={setSelectedSessionId}
      />

      <GraphBuilderPanel
        graphs={snap.graphs ?? []}
        executions={snap.graph_executions ?? []}
        busy={busy}
        onCreateGraph={onCreateGraph}
        onRunGraph={onRunGraph}
        onResumeGraph={onResumeGraph}
        onRunChopEval={onRunChopEval}
      />

      <RpmKeyPoolPanel
        workers={snap.workers}
        rpmCheck={state.rpmCheck}
        busy={busy}
        onCheckRpm={onCheckRpm}
        onSimulate429={onSimulate429}
        onResetKey={onResetKey}
        onAdjustProviderRpm={onAdjustProviderRpm}
      />

      {/* Live Running Workers + Escalation Demo */}
      <div className="grid grid-cols-1 lg:grid-cols-12 gap-6">
        <section className="lg:col-span-7 rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] overflow-hidden">
          <div className="px-6 py-4 border-b border-zinc-200 dark:border-zinc-800 flex items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <Layers className="w-4 h-4 text-indigo-600 dark:text-indigo-400" />
              <h2 className="text-sm font-semibold text-zinc-950 dark:text-white">
                File-Path Leases ({swarm?.active_leases.length ?? 0})
              </h2>
            </div>
            <button
              type="button"
              disabled={busy}
              onClick={() =>
                void onTriggerEscalation(
                  'Fix subtle race condition in core/src/agents.rs and verify cargo test'
                )
              }
              className="px-3 py-1 rounded-md border border-zinc-200 dark:border-zinc-700 text-[11px] font-mono text-zinc-700 dark:text-zinc-300 hover:bg-zinc-50 dark:hover:bg-zinc-800 whitespace-nowrap shrink-0"
            >
              Test Escalation → Claude
            </button>
          </div>

          {(swarm?.active_leases ?? []).length === 0 ? (
            <div className="p-10 text-center space-y-2">
              <div className="text-sm font-medium text-zinc-950 dark:text-white">
                No worktree path leases allocated
              </div>
              <p className="text-xs text-zinc-500 dark:text-zinc-400">
                Launch a swarm wave above to inspect non-overlapping glob locks.
              </p>
            </div>
          ) : (
            <div className="overflow-x-auto">
              <table className="w-full text-left border-collapse text-xs font-mono">
                <thead>
                  <tr className="bg-zinc-50 dark:bg-[#18181B]/70 border-b border-zinc-200 dark:border-zinc-800 text-zinc-500 dark:text-zinc-400 text-[10.5px]">
                    <th className="py-3 px-4 font-medium">Run ID</th>
                    <th className="py-3 px-4 font-medium">Path Globs</th>
                    <th className="py-3 px-4 font-medium">Worktree</th>
                    <th className="py-3 px-4 font-medium">Sandbox</th>
                    <th className="py-3 px-4 font-medium text-right">State</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-zinc-200 dark:divide-zinc-800 tabular-nums">
                  {(swarm?.active_leases ?? []).slice(0, 10).map((lease) => (
                    <tr key={lease.run_id} className="hover:bg-zinc-50 dark:hover:bg-zinc-900/40">
                      <td className="py-3 px-4 text-zinc-950 dark:text-white font-medium">
                        {lease.run_id}
                      </td>
                      <td className="py-3 px-4 text-indigo-600 dark:text-indigo-400">
                        {lease.globs.join(', ')}
                      </td>
                      <td className="py-3 px-4 text-zinc-500 dark:text-zinc-400">
                        {lease.worktree_path}
                      </td>
                      <td className="py-3 px-4 text-zinc-600 dark:text-zinc-300">
                        {lease.sandbox_tier}
                      </td>
                      <td
                        className={`py-3 px-4 text-right font-medium ${
                          lease.lease_state === 'active'
                            ? 'text-emerald-600 dark:text-emerald-400'
                            : 'text-zinc-400 dark:text-zinc-500'
                        }`}
                      >
                        {lease.lease_state}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </section>

        {/* Serial Merge Queue + Active PID Kill */}
        <section className="lg:col-span-5 rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] overflow-hidden flex flex-col">
          <div className="px-6 py-4 border-b border-zinc-200 dark:border-zinc-800 flex items-center justify-between">
            <h2 className="text-sm font-semibold text-zinc-950 dark:text-white">
              Merge Queue &amp; Live PIDs
            </h2>
            <span className="text-[11px] font-mono text-zinc-500 dark:text-zinc-400 tabular-nums">
              {snap.workers_live.length} live · {swarm?.merge_queue.length ?? 0} merges
            </span>
          </div>

          <div className="divide-y divide-zinc-200 dark:divide-zinc-800 text-xs font-mono">
            {snap.workers_live.slice(0, 4).map((w) => (
              <div key={w.pid} className="px-5 py-3 flex items-center justify-between gap-3">
                <div className="min-w-0">
                  <div className="font-semibold text-zinc-950 dark:text-white truncate">
                    PID {w.pid} · {w.worker}
                  </div>
                  <div className="text-[10.5px] text-zinc-500 dark:text-zinc-400 truncate">
                    {w.task}
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() => void onKillWorker(w.pid)}
                  className="px-2.5 py-1 rounded border border-red-300 dark:border-red-800 text-red-600 dark:text-red-400 hover:bg-red-50 dark:hover:bg-red-950/40 shrink-0"
                >
                  SIGTERM
                </button>
              </div>
            ))}

            {(swarm?.merge_queue ?? []).slice(0, 6).map((item) => (
              <div key={item.run_id} className="px-5 py-3 flex items-center justify-between gap-2">
                <div className="min-w-0">
                  <div className="text-zinc-950 dark:text-zinc-200 truncate">{item.run_id}</div>
                  <div className="text-[10.5px] text-zinc-500 dark:text-zinc-400 truncate">
                    {item.branch_or_worktree} · {item.gate_cmd}
                  </div>
                </div>
                <span
                  className={`shrink-0 font-medium ${
                    item.status === 'merged'
                      ? 'text-emerald-600 dark:text-emerald-400'
                      : item.status === 'verifying'
                        ? 'text-indigo-600 dark:text-indigo-400'
                        : 'text-zinc-500 dark:text-zinc-400'
                  }`}
                >
                  {item.status}
                </span>
              </div>
            ))}

            {snap.workers_live.length === 0 && (swarm?.merge_queue ?? []).length === 0 && (
              <div className="p-8 text-center text-zinc-500 dark:text-zinc-400">
                Serial merge queue idle. Verified worktrees rebase and test sequentially.
              </div>
            )}
          </div>
        </section>
      </div>

      {/* Hermes Self-Improving Learning Loop & Anti-Stall Controls */}
      <section className="rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] overflow-hidden">
        <div className="px-6 py-4 border-b border-zinc-200 dark:border-zinc-800 flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2">
            <Sparkles className="w-4 h-4 text-indigo-600 dark:text-indigo-400" />
            <h2 className="text-sm font-semibold text-zinc-950 dark:text-white">
              Hermes Self-Improving Loop · Recall · Anti-Stall
            </h2>
          </div>

          <div className="flex flex-wrap items-center gap-2 font-mono text-[11px]">
            {onUpdateLearningSettings && (
              <>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() =>
                    void onUpdateLearningSettings({
                      auto_promote_dag: !(learning?.auto_promote_dag ?? true),
                    })
                  }
                  className={`px-2.5 py-1 rounded border transition-colors whitespace-nowrap shrink-0 ${
                    learning?.auto_promote_dag ?? true
                      ? 'border-indigo-500/40 bg-indigo-500/10 text-indigo-600 dark:text-indigo-400 font-semibold'
                      : 'border-zinc-200 dark:border-zinc-700 text-zinc-500 dark:text-zinc-400'
                  }`}
                >
                  Auto-Promote DAG: {learning?.auto_promote_dag ?? true ? 'ON' : 'OFF'}
                </button>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() =>
                    void onUpdateLearningSettings({
                      hermes_auto_propose: !(learning?.hermes_auto_propose ?? true),
                    })
                  }
                  className={`px-2.5 py-1 rounded border transition-colors whitespace-nowrap shrink-0 ${
                    learning?.hermes_auto_propose ?? true
                      ? 'border-emerald-500/40 bg-emerald-500/10 text-emerald-700 dark:text-emerald-400 font-semibold'
                      : 'border-zinc-200 dark:border-zinc-700 text-zinc-500 dark:text-zinc-400'
                  }`}
                >
                  Auto-Propose: {learning?.hermes_auto_propose ?? true ? 'ON' : 'OFF'}
                </button>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() =>
                    void onUpdateLearningSettings({
                      hermes_auto_apply_passed: !(learning?.hermes_auto_apply_passed ?? false),
                    })
                  }
                  className={`px-2.5 py-1 rounded border transition-colors whitespace-nowrap shrink-0 ${
                    learning?.hermes_auto_apply_passed
                      ? 'border-amber-500/40 bg-amber-500/10 text-amber-700 dark:text-amber-400 font-semibold'
                      : 'border-zinc-200 dark:border-zinc-700 text-zinc-500 dark:text-zinc-400'
                  }`}
                >
                  Auto-Apply: {learning?.hermes_auto_apply_passed ? 'ON' : 'Manual'}
                </button>
              </>
            )}
            {onProposeHermes && (
              <button
                type="button"
                disabled={busy}
                onClick={() => void onProposeHermes()}
                className="px-3 py-1 rounded bg-zinc-950 hover:bg-zinc-800 dark:bg-zinc-100 dark:hover:bg-white text-white dark:text-zinc-950 font-semibold whitespace-nowrap shrink-0"
              >
                Propose From Failures
              </button>
            )}
          </div>
        </div>

        {/* Metrics & Stall Timeout Bar */}
        <div className="grid grid-cols-2 lg:grid-cols-5 border-b border-zinc-200 dark:border-zinc-800 divide-y lg:divide-y-0 lg:divide-x divide-zinc-200 dark:divide-zinc-800 font-mono tabular-nums">
          <div className="p-4">
            <div className="text-[11px] text-zinc-500 dark:text-zinc-400">FTS5 Recall Index</div>
            <div className="text-lg font-semibold text-zinc-950 dark:text-white mt-0.5">
              {hermes?.fts_indexed_runs ?? 0} runs
            </div>
          </div>
          <div className="p-4">
            <div className="text-[11px] text-zinc-500 dark:text-zinc-400">Routing Priors</div>
            <div className="text-lg font-semibold text-zinc-950 dark:text-white mt-0.5">
              {hermes?.priors_count ?? 0} policies
            </div>
          </div>
          <div className="p-4">
            <div className="text-[11px] text-zinc-500 dark:text-zinc-400">Stalls Broken</div>
            <div className="text-lg font-semibold text-amber-600 dark:text-amber-400 mt-0.5">
              {hermes?.stalled_runs_detected ?? 0}
            </div>
          </div>
          <div className="p-4">
            <div className="text-[11px] text-zinc-500 dark:text-zinc-400">Steering Patches</div>
            <div className="text-lg font-semibold text-indigo-600 dark:text-indigo-400 mt-0.5">
              {hermes?.pending_proposals ?? 0} pending · {hermes?.applied_proposals ?? 0} applied
            </div>
          </div>
          <div className="p-4 flex items-center justify-between gap-2">
            <div>
              <div className="text-[11px] text-zinc-500 dark:text-zinc-400">Stall Watch (s)</div>
              <input
                type="number"
                min={30}
                max={3600}
                value={stallTimeoutDraft}
                onChange={(e) => setStallTimeoutDraft(e.target.value)}
                className="mt-1 w-20 h-7 px-2 rounded border border-zinc-200 dark:border-zinc-700 bg-zinc-50 dark:bg-[#09090B] text-xs font-mono text-zinc-950 dark:text-white"
              />
            </div>
            {onUpdateLearningSettings && (
              <button
                type="button"
                disabled={busy}
                onClick={() =>
                  void onUpdateLearningSettings({
                    stall_timeout_s: Math.max(30, Number(stallTimeoutDraft) || 120),
                  })
                }
                className="px-2.5 py-1.5 rounded border border-zinc-200 dark:border-zinc-700 text-[11px] text-zinc-700 dark:text-zinc-300 hover:bg-zinc-50 dark:hover:bg-zinc-800 shrink-0"
              >
                Save
              </button>
            )}
          </div>
        </div>

        {/* Outcome-Weighted Routing Priors Table + Pending Proposals */}
        <div className="grid grid-cols-1 lg:grid-cols-12 divide-y lg:divide-y-0 lg:divide-x divide-zinc-200 dark:divide-zinc-800">
          <div className="lg:col-span-6 p-5 space-y-3">
            <div className="text-xs font-semibold text-zinc-950 dark:text-white">
              Outcome-Weighted Routing Priors
            </div>
            {(hermes?.priors ?? []).length === 0 ? (
              <div className="text-xs font-mono text-zinc-500 dark:text-zinc-400 py-4">
                No routing priors recorded yet. Dispatch runs to populate outcome weights.
              </div>
            ) : (
              <div className="overflow-x-auto">
                <table className="w-full text-left border-collapse text-[11px] font-mono tabular-nums">
                  <thead>
                    <tr className="border-b border-zinc-200 dark:border-zinc-800 text-zinc-500 dark:text-zinc-400">
                      <th className="py-2 pr-2 font-medium">Mode · Task</th>
                      <th className="py-2 px-2 font-medium">Worker</th>
                      <th className="py-2 px-2 font-medium text-right">Pass</th>
                      <th className="py-2 pl-2 font-medium text-right">Avg ms</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-zinc-200 dark:divide-zinc-800">
                    {(hermes?.priors ?? []).slice(0, 6).map((pr) => {
                      const pct =
                        pr.attempts > 0 ? Math.round((pr.successes / pr.attempts) * 100) : 100;
                      return (
                        <tr key={pr.key}>
                          <td className="py-2 pr-2 text-zinc-700 dark:text-zinc-300">
                            {pr.cognitive_mode} · {pr.task_class}
                          </td>
                          <td className="py-2 px-2 font-semibold text-zinc-950 dark:text-white">
                            {pr.worker}
                          </td>
                          <td className="py-2 px-2 text-right text-emerald-600 dark:text-emerald-400">
                            {pct}% ({pr.successes}/{pr.attempts})
                          </td>
                          <td className="py-2 pl-2 text-right text-zinc-500 dark:text-zinc-400">
                            {Math.round(pr.avg_elapsed_ms)}ms
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            )}
          </div>

          <div className="lg:col-span-6 p-5 space-y-3">
            <div className="text-xs font-semibold text-zinc-950 dark:text-white">
              Trace-to-Steering Patch Proposals
            </div>
            {(hermes?.proposals ?? []).length === 0 ? (
              <div className="text-xs font-mono text-zinc-500 dark:text-zinc-400 py-4">
                No pending skill/steering patches. Click Propose From Failures after a repeated error.
              </div>
            ) : (
              <div className="space-y-3">
                {(hermes?.proposals ?? []).slice(0, 4).map((prop) => (
                  <div
                    key={prop.id}
                    className="p-3.5 rounded-lg border border-zinc-200 dark:border-zinc-800 bg-zinc-50 dark:bg-[#09090B] space-y-2 text-xs"
                  >
                    <div className="flex flex-wrap items-start justify-between gap-2">
                      <div className="min-w-0">
                        <div className="font-semibold text-zinc-950 dark:text-white">
                          {prop.title}
                        </div>
                        <div className="text-[10.5px] font-mono text-zinc-500 dark:text-zinc-400">
                          ~/.lingonberry/{prop.target_path} · {prop.status} · sig: {prop.trigger_signature}
                        </div>
                      </div>

                      {prop.status === 'pending' && (onApproveProposal || onRejectProposal) && (
                        <div className="flex items-center gap-1.5 font-mono text-[11px] shrink-0">
                          {onApproveProposal && (
                            <button
                              type="button"
                              disabled={busy}
                              onClick={() => void onApproveProposal(prop.id)}
                              className="px-2.5 py-1 rounded bg-emerald-600 hover:bg-emerald-700 text-white font-semibold inline-flex items-center gap-1 whitespace-nowrap"
                            >
                              <CheckCircle2 className="w-3 h-3" />
                              <span>Approve &amp; Apply</span>
                            </button>
                          )}
                          {onRejectProposal && (
                            <button
                              type="button"
                              disabled={busy}
                              onClick={() => void onRejectProposal(prop.id)}
                              className="px-2.5 py-1 rounded border border-red-300 dark:border-red-800 text-red-600 dark:text-red-400 hover:bg-red-50 dark:hover:bg-red-950/40 inline-flex items-center gap-1 whitespace-nowrap"
                            >
                              <XCircle className="w-3 h-3" />
                              <span>Reject</span>
                            </button>
                          )}
                        </div>
                      )}
                    </div>
                    <p className="text-[11px] text-zinc-600 dark:text-zinc-400">{prop.rationale}</p>
                    <pre className="p-2 rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] font-mono text-[10px] text-zinc-700 dark:text-zinc-300 overflow-x-auto whitespace-pre-wrap">
                      {prop.diff_text}
                    </pre>
                  </div>
                ))}
              </div>
            )}
          </div>
        </div>
      </section>

      {/* Tiered Isolation Policy Breakdown */}
      <section className="rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] grid grid-cols-1 md:grid-cols-2 divide-y md:divide-y-0 md:divide-x divide-zinc-200 dark:divide-zinc-800">
        <div className="p-6 space-y-3">
          <div className="flex items-center gap-2 text-sm font-semibold text-zinc-950 dark:text-white">
            <Shield className="w-4 h-4 text-emerald-600 dark:text-emerald-400" />
            <span>Tier 1 · Local macOS Seatbelt (SBPL)</span>
          </div>
          <p className="text-xs text-zinc-600 dark:text-zinc-400 leading-relaxed">
            Confines writes to the leased worktree while denying reads on ~/.ssh, Keychains, .env,
            and api.token.
          </p>
          <pre className="p-3 rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800 font-mono text-[10.5px] text-zinc-700 dark:text-zinc-300 overflow-x-auto">
{`(version 1)
(allow default)
(deny file-read* (subpath "~/.ssh") (subpath "~/.aws") (literal "~/.lingonberry/api.token"))
(deny file-write* (require-not (subpath "/tmp/lb-wt/<run_id>")))`}
          </pre>
        </div>

        <div className="p-6 space-y-3">
          <div className="flex items-center gap-2 text-sm font-semibold text-zinc-950 dark:text-white">
            <Shield className="w-4 h-4 text-indigo-600 dark:text-indigo-400" />
            <span>Tier 2 · Ephemeral Docker (Overnight Specs)</span>
          </div>
          <p className="text-xs text-zinc-600 dark:text-zinc-400 leading-relaxed">
            Drops Linux capabilities, mounts root read-only, caps memory/CPU, and keeps raw API
            keys on the host proxy.
          </p>
          <pre className="p-3 rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800 font-mono text-[10.5px] text-zinc-700 dark:text-zinc-300 overflow-x-auto">
{`docker run --rm --read-only --cap-drop=ALL --security-opt=no-new-privileges \\
  --memory=2g --cpus=2 -e NODE_OPTIONS="--max-old-space-size=1536" \\
  -v /tmp/lb-wt/<run_id>:/workspace:rw lingonberry-worker:latest`}
          </pre>
        </div>
      </section>
    </div>
  );
};
