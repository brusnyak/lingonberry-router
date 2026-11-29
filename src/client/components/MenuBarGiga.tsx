import React, { useMemo, useState } from 'react';
import {
  CheckCircle2,
  ChevronRight,
  Cpu,
  Gauge,
  PauseCircle,
  Play,
  Settings,
  Shield,
  Terminal,
  XCircle,
} from 'lucide-react';
import type { RouterRuntimeState } from '../lib/routerClient';
import type { KiroSpecManifest, SessionRow, WorkerStatus } from '../../types';
import idleMockupImg from '../../assets/images/menubar_idle_preview_1795822249074.jpg';
import activeMockupImg from '../../assets/images/menubar_active_preview_1795822249329.jpg';

export type MenuBarViewMode = 'interactive' | 'mockup-idle' | 'mockup-active';
export type MenuBarLayoutMode = 'compact' | 'classic';

const LAYOUT_STORAGE_KEY = 'lingonberry.menubar.layout';

interface MenuBarGigaProps {
  state: RouterRuntimeState;
  busy: boolean;
  initialViewMode?: MenuBarViewMode;
  onRefresh: () => Promise<void> | void;
  onKillWorker: (pid: number) => Promise<void> | void;
  onAdjustProviderRpm: (provider: string, nextRpm: number) => Promise<void> | void;
  onToggleJob?: (name: string) => Promise<void> | void;
  onRunJob?: (name: string) => Promise<void> | void;
  onHealJob?: (name: string) => Promise<void> | void;
  onRoute?: (p: { prompt: string; caller: string; worktree: boolean }) => Promise<void> | void;
  onRun?: (p: {
    prompt: string;
    caller: string;
    worktree: boolean;
    simulate_fault: 'none' | '429' | 'truncated' | 'gate-escalate';
    live_api: boolean;
  }) => Promise<void> | void;
  onFanout?: (p: { prompt: string; caller: string; worktree: boolean }) => Promise<void> | void;
  onSetIdle?: () => Promise<void> | void;
  onApproveSpec?: (specId: string) => Promise<void> | void;
  onRunSpec?: (specId: string) => Promise<void> | void;
  onToggleChannel?: (id: string) => Promise<void> | void;
  onResetKey?: (name: string) => Promise<void> | void;
  onResumeGraph?: (
    graphId: string,
    executionId: string,
    action: 'approve' | 'reject',
    note?: string
  ) => Promise<void> | void;
  onOpenCronTab?: () => void;
  onOpenAgentsTab?: () => void;
}

const isRunning = (s: SessionRow) => s.state === 'running' || s.state === 'leased';
const isBlocked = (s: SessionRow) => ['blocked', 'escalated', 'failed'].includes(s.state);

function clock(ts: number): string {
  const d = new Date(ts * 1000);
  return Number.isNaN(d.getTime())
    ? '--:--'
    : d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hour12: false });
}

function clockFull(ts: number): string {
  const d = new Date(ts * 1000);
  return Number.isNaN(d.getTime())
    ? '--:--:--'
    : d.toLocaleTimeString([], {
        hour: '2-digit',
        minute: '2-digit',
        second: '2-digit',
        hour12: false,
      });
}

function ago(ts: number): string {
  const s = Math.max(0, Date.now() / 1000 - ts);
  if (s < 60) return `${Math.round(s)}s ago`;
  if (s < 3600) return `${Math.round(s / 60)}m ago`;
  return `${Math.round(s / 3600)}h ago`;
}

function dur(sec: number): string {
  if (sec < 60) return `${sec.toFixed(0)}s`;
  return `${Math.floor(sec / 60)}m ${Math.round(sec % 60)}s`;
}

export const MenuBarGiga: React.FC<MenuBarGigaProps> = ({
  state,
  busy,
  initialViewMode = 'interactive',
  onRefresh,
  onKillWorker,
  onAdjustProviderRpm,
  onToggleJob,
  onRunJob,
  onRun,
  onFanout,
  onSetIdle,
  onApproveSpec,
  onRunSpec,
  onToggleChannel,
  onResumeGraph,
}) => {
  const snap = state.snapshot;
  const [viewMode, setViewMode] = useState<MenuBarViewMode>(initialViewMode);
  const [layoutMode, setLayoutMode] = useState<MenuBarLayoutMode>(() => {
    if (typeof window !== 'undefined') {
      const saved = window.localStorage.getItem(LAYOUT_STORAGE_KEY);
      if (saved === 'compact' || saved === 'classic') return saved;
    }
    return 'compact';
  });
  const [setupOpen, setSetupOpen] = useState(false);
  const [setupTab, setSetupTab] = useState<'keys' | 'channels' | 'specs'>('keys');
  const [filter, setFilter] = useState<'all' | 'active' | 'blocked' | 'done'>('all');
  const [openId, setOpenId] = useState<string | null>(null);
  const [idleImgFailed, setIdleImgFailed] = useState(false);
  const [activeImgFailed, setActiveImgFailed] = useState(false);
  const [menubarSvgFailed, setMenubarSvgFailed] = useState(false);

  const selectLayout = (next: MenuBarLayoutMode) => {
    setLayoutMode(next);
    if (typeof window !== 'undefined') {
      window.localStorage.setItem(LAYOUT_STORAGE_KEY, next);
    }
  };

  const running = useMemo(() => snap.sessions.filter(isRunning), [snap.sessions]);
  const blocked = useMemo(() => snap.sessions.filter(isBlocked), [snap.sessions]);
  const done = useMemo(() => snap.sessions.filter((s) => s.state === 'done'), [snap.sessions]);
  const finished = snap.overview.completed_24h + snap.overview.failed_24h;
  const successPct = finished === 0 ? null : (snap.overview.completed_24h / finished) * 100;
  const waitingCheckpoints = useMemo(
    () => (snap.graph_executions ?? []).filter((e) => e.status === 'waiting_human' && e.waiting_checkpoint),
    [snap.graph_executions]
  );
  const hasActive = running.length > 0 || snap.workers_live.length > 0;

  const managedJobs = useMemo(
    () => snap.jobs.filter((j) => !j.read_only),
    [snap.jobs]
  );
  const readOnlyHostJobs = useMemo(
    () => snap.jobs.filter((j) => Boolean(j.read_only)),
    [snap.jobs]
  );

  const visibleSessions = useMemo(() => {
    const list =
      filter === 'active'
        ? running
        : filter === 'blocked'
          ? blocked
          : filter === 'done'
            ? done
            : snap.sessions;
    return list.slice(0, 5);
  }, [filter, snap.sessions, running, blocked, done]);

  const activeCallers = useMemo(() => {
    const seen = new Map<string, number>();
    for (const s of running) {
      const c = s.caller ?? 'shell';
      seen.set(c, (seen.get(c) ?? 0) + 1);
    }
    if (seen.size === 0) {
      for (const ev of (snap.dispatch_events ?? []).slice(0, 2)) {
        seen.set(ev.caller, (seen.get(ev.caller) ?? 0) + 1);
      }
    }
    return Array.from(seen.entries());
  }, [running, snap.dispatch_events]);

  const providers = useMemo(() => {
    const map = new Map<string, WorkerStatus[]>();
    for (const w of snap.workers) {
      const p = (w.provider || 'local').toLowerCase();
      map.set(p, [...(map.get(p) ?? []), w]);
    }
    return Array.from(map.entries()).map(([provider, workers]) => ({
      provider,
      workers,
      rpm: workers[0]?.rpm_limit ?? 0,
      calls: workers.reduce((n, w) => n + w.calls_24h, 0),
      inflight: workers.reduce((n, w) => n + (w.inflight ?? 0), 0),
    }));
  }, [snap.workers]);

  const watchdog = snap.watchdog;
  const sandbox = snap.sandbox;
  const swarm = snap.swarm;
  const gateway = snap.gateway;
  const specs: KiroSpecManifest[] = snap.specs ?? [];
  const rpmCheck = state.rpmCheck;
  const rpmTotalCap =
    rpmCheck?.rpm_limit ?? snap.workers.reduce((s, w) => s + (w.rpm_limit ?? 40), 0);
  const liveRpmUsed =
    rpmCheck?.rpm_used ??
    Object.values(watchdog?.provider_rpm_used ?? {}).reduce((a, b) => a + b, 0);
  const rpmHeadroom = rpmCheck?.headroom ?? Math.max(0, rpmTotalCap - liveRpmUsed);
  const rpmPct =
    rpmTotalCap > 0 ? Math.min(100, Math.round((rpmHeadroom / rpmTotalCap) * 100)) : 100;
  const pendingProposalsCount = snap.hermes?.pending_proposals ?? 0;
  const ramPct = watchdog?.ram_used_pct ?? 40;
  const ramUsedGb = snap.system.ram_used_gb ?? 8.1;
  const ramTotalGb = snap.system.ram_total_gb ?? 20.0;

  return (
    <section className="w-full rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] text-zinc-950 dark:text-zinc-100 overflow-hidden">
      <style>{`
        @keyframes lb-flow { to { stroke-dashoffset: -20; } }
        .lb-flow { stroke-dasharray: 5 5; animation: lb-flow 1.1s linear infinite; }
      `}</style>

      {/* Simulator Toolbar */}
      <div className="px-5 py-3.5 border-b border-zinc-200 dark:border-zinc-800 bg-zinc-50/70 dark:bg-[#18181B]/60 flex flex-wrap items-center justify-between gap-3">
        <div className="flex flex-wrap items-center gap-2">
          <div className="flex items-center gap-1 p-1 rounded-lg bg-zinc-200/70 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800">
            {(
              [
                { id: 'interactive', label: 'Interactive Popover' },
                { id: 'mockup-idle', label: 'Mockup: Idle' },
                { id: 'mockup-active', label: 'Mockup: Active' },
              ] as const
            ).map((item) => (
              <button
                key={item.id}
                type="button"
                onClick={() => setViewMode(item.id)}
                className={`px-3 py-1 rounded-md text-[11px] font-mono font-medium transition-colors whitespace-nowrap shrink-0 ${
                  viewMode === item.id
                    ? 'bg-white dark:bg-zinc-800 text-zinc-950 dark:text-white shadow-2xs'
                    : 'text-zinc-600 dark:text-zinc-400 hover:text-zinc-950 dark:hover:text-white'
                }`}
              >
                {item.label}
              </button>
            ))}
          </div>

          {viewMode === 'interactive' && (
            <div
              role="group"
              aria-label="Menu bar layout mode"
              className="flex items-center gap-1 p-1 rounded-lg bg-zinc-200/70 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800"
            >
              {(
                [
                  { id: 'compact', label: 'Compact (Idle/Active)' },
                  { id: 'classic', label: 'Classic' },
                ] as const
              ).map((item) => (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => selectLayout(item.id)}
                  className={`px-2.5 py-1 rounded-md text-[11px] font-mono font-medium transition-colors whitespace-nowrap shrink-0 ${
                    layoutMode === item.id
                      ? 'bg-white dark:bg-zinc-800 text-zinc-950 dark:text-white shadow-2xs'
                      : 'text-zinc-600 dark:text-zinc-400 hover:text-zinc-950 dark:hover:text-white'
                  }`}
                >
                  {item.label}
                </button>
              ))}
            </div>
          )}
        </div>

        {viewMode === 'interactive' && (
          <div className="flex flex-wrap items-center gap-2 text-[11px] font-mono">
            {onSetIdle && (
              <button
                type="button"
                disabled={busy}
                onClick={() => void onSetIdle()}
                className="px-3 py-1.5 rounded-md border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-zinc-700 dark:text-zinc-300 hover:bg-zinc-100 dark:hover:bg-zinc-800 whitespace-nowrap shrink-0"
              >
                Idle State
              </button>
            )}
            {onFanout && (
              <button
                type="button"
                disabled={busy}
                onClick={() =>
                  void onFanout({
                    prompt: 'Verify Seatbelt SBPL worktree boundaries and API token guard',
                    caller: 'tg:owner',
                    worktree: true,
                  })
                }
                className="px-3 py-1.5 rounded-md bg-zinc-950 hover:bg-zinc-800 dark:bg-zinc-100 dark:hover:bg-white text-white dark:text-zinc-950 font-semibold whitespace-nowrap shrink-0 transition-colors"
              >
                Active Swarm
              </button>
            )}
            {onRun && (
              <button
                type="button"
                disabled={busy}
                onClick={() =>
                  void onRun({
                    prompt: 'Refactor auth token rotation & run cargo test',
                    caller: 'mcp:claude',
                    worktree: true,
                    simulate_fault: 'gate-escalate',
                    live_api: false,
                  })
                }
                className="px-3 py-1.5 rounded-md border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-zinc-700 dark:text-zinc-300 hover:bg-zinc-100 dark:hover:bg-zinc-800 whitespace-nowrap shrink-0"
              >
                Test Escalation
              </button>
            )}
          </div>
        )}
      </div>

      {/* Mode 2 & 3: Generated Native macOS Mockups */}
      {viewMode === 'mockup-idle' && (
        <div className="p-6 sm:p-8 bg-zinc-50 dark:bg-[#09090B] space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-2 text-xs font-mono text-zinc-500 dark:text-zinc-400">
            <span>macOS SwiftUI MenuBarExtra · Idle</span>
            <span>Collapsed graph · Hidden worker cards</span>
          </div>
          {!idleImgFailed ? (
            <img
              src={idleMockupImg}
              alt="macOS SwiftUI Lingonberry Menu Bar Idle State Preview"
              referrerPolicy="no-referrer"
              onError={() => setIdleImgFailed(true)}
              className="w-full rounded-lg border border-zinc-200 dark:border-zinc-800 object-cover max-h-[520px]"
            />
          ) : (
            <div className="w-full rounded-lg border border-zinc-200 dark:border-zinc-800 bg-zinc-900 p-8 text-center font-mono text-xs text-zinc-300">
              macOS Idle Popover — Router idle · Watchdog Normal
            </div>
          )}
        </div>
      )}

      {viewMode === 'mockup-active' && (
        <div className="p-6 sm:p-8 bg-zinc-50 dark:bg-[#09090B] space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-2 text-xs font-mono text-zinc-500 dark:text-zinc-400">
            <span>macOS SwiftUI MenuBarExtra · Active Swarm</span>
            <span>Caller → Router → Worker curves · Kill PID</span>
          </div>
          {!activeImgFailed ? (
            <img
              src={activeMockupImg}
              alt="macOS SwiftUI Lingonberry Menu Bar Active Swarm State Preview"
              referrerPolicy="no-referrer"
              onError={() => setActiveImgFailed(true)}
              className="w-full rounded-lg border border-zinc-200 dark:border-zinc-800 object-cover max-h-[520px]"
            />
          ) : (
            <div className="w-full rounded-lg border border-zinc-200 dark:border-zinc-800 bg-zinc-900 p-8 text-center font-mono text-xs text-zinc-300">
              macOS Active Swarm — Live orchestration curves + PID controls
            </div>
          )}
        </div>
      )}

      {/* Mode 1: Interactive SwiftUI-Faithful Popover Simulator */}
      {viewMode === 'interactive' && (
        <div className="p-6 sm:p-10 bg-zinc-50 dark:bg-[#09090B] flex flex-col items-center gap-3">
          {/* Realistic macOS Top Menu Bar Strip showing monochrome template Lingonberry icon */}
          <div className="w-full max-w-[540px] px-4 h-7 rounded-lg bg-zinc-200/80 dark:bg-[#18181B] border border-zinc-300/70 dark:border-zinc-800 flex items-center justify-end gap-4 text-[11px] font-mono text-zinc-700 dark:text-zinc-200">
            <span className="mr-auto text-[10.5px] text-zinc-500 dark:text-zinc-400">
              macOS Menu Bar Preview
            </span>
            <span className="inline-flex items-center justify-center px-2 py-0.5 rounded bg-white/80 dark:bg-zinc-800 shadow-2xs">
              {!menubarSvgFailed ? (
                <img
                  src="/assets/lingonberry-menubar.svg"
                  alt="Lingonberry template menu bar icon"
                  referrerPolicy="no-referrer"
                  onError={() => setMenubarSvgFailed(true)}
                  className="w-4 h-4 dark:invert"
                />
              ) : (
                <span className="text-[10px] font-semibold">LB</span>
              )}
            </span>
            <span className="tabular-nums text-zinc-600 dark:text-zinc-300">Tue 09:41</span>
          </div>

          <div
            className={`w-full rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] shadow-2xl overflow-hidden transition-all ${
              layoutMode === 'compact' ? 'max-w-[440px]' : 'max-w-[540px]'
            }`}
          >
            {/* Popover Header */}
            <div className="px-4 py-3 border-b border-zinc-200 dark:border-zinc-800 flex items-center justify-between gap-2">
              <div className="flex items-center gap-2 min-w-0">
                <span className="text-[13px] font-semibold tracking-tight text-zinc-950 dark:text-white whitespace-nowrap shrink-0">
                  Lingonberry
                </span>
                <span className="text-[11px] font-mono text-emerald-600 dark:text-emerald-400 whitespace-nowrap shrink-0">
                  127.0.0.1:8799
                </span>
              </div>

              <div className="flex items-center gap-2 text-[11px] font-mono shrink-0">
                <span
                  className={
                    hasActive
                      ? 'text-indigo-600 dark:text-indigo-400 font-semibold'
                      : 'text-zinc-400 dark:text-zinc-500'
                  }
                >
                  {hasActive ? `${running.length} active` : 'idle'}
                  {pendingProposalsCount > 0 ? ` · ${pendingProposalsCount} patch` : ''}
                </span>
                <button
                  type="button"
                  onClick={() => setSetupOpen((v) => !v)}
                  className={`px-2 py-1 rounded-md border text-[11px] transition-colors whitespace-nowrap shrink-0 ${
                    setupOpen
                      ? 'border-indigo-500/40 bg-indigo-500/10 text-indigo-600 dark:text-indigo-400'
                      : 'border-zinc-200 dark:border-zinc-700 text-zinc-700 dark:text-zinc-300 hover:bg-zinc-100 dark:hover:bg-zinc-800'
                  }`}
                >
                  {setupOpen ? 'Done' : 'Setup'}
                </button>
                <button
                  type="button"
                  onClick={() => void onRefresh()}
                  disabled={busy}
                  className="px-2 py-1 rounded-md border border-zinc-200 dark:border-zinc-700 text-zinc-600 dark:text-zinc-300 hover:bg-zinc-100 dark:hover:bg-zinc-800 whitespace-nowrap shrink-0"
                >
                  {busy ? 'Sync…' : 'Sync'}
                </button>
              </div>
            </div>

            {/* Collapsible Setup Drawer (shared between Compact and Classic) */}
            {setupOpen && (
              <div className="p-4 border-b border-zinc-200 dark:border-zinc-800 bg-zinc-50/60 dark:bg-[#09090B]/60 space-y-3">
                <div className="flex items-center gap-1 p-1 rounded-lg bg-zinc-200/70 dark:bg-zinc-900 border border-zinc-200 dark:border-zinc-800">
                  {(
                    [
                      { id: 'keys', label: 'Keys & RPM' },
                      { id: 'channels', label: 'Channels & pi' },
                      { id: 'specs', label: `Kiro Specs (${specs.length})` },
                    ] as const
                  ).map((t) => (
                    <button
                      key={t.id}
                      type="button"
                      onClick={() => setSetupTab(t.id)}
                      className={`flex-1 py-1 rounded-md text-[11px] font-mono transition-colors whitespace-nowrap shrink-0 ${
                        setupTab === t.id
                          ? 'bg-white dark:bg-zinc-800 text-zinc-950 dark:text-white font-semibold'
                          : 'text-zinc-500 dark:text-zinc-400'
                      }`}
                    >
                      {t.label}
                    </button>
                  ))}
                </div>

                {setupTab === 'keys' && (
                  <div className="space-y-2 font-mono text-[11px]">
                    {providers.map((p) => (
                      <div
                        key={p.provider}
                        className="flex items-center justify-between py-1 border-b border-zinc-200/70 dark:border-zinc-800/70 last:border-0"
                      >
                        <div>
                          <span className="font-semibold text-zinc-950 dark:text-white">
                            {p.provider}
                          </span>
                          <span className="text-zinc-500 dark:text-zinc-400 ml-2 tabular-nums">
                            {p.workers.length} slot{p.workers.length === 1 ? '' : 's'} · {p.calls}{' '}
                            calls
                          </span>
                        </div>
                        <div className="flex items-center gap-1.5 tabular-nums">
                          <button
                            type="button"
                            onClick={() =>
                              void onAdjustProviderRpm(p.provider, Math.max(5, p.rpm - 5))
                            }
                            className="w-6 h-6 rounded border border-zinc-200 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800"
                          >
                            −
                          </button>
                          <span className="w-14 text-center">{p.rpm}/min</span>
                          <button
                            type="button"
                            onClick={() =>
                              void onAdjustProviderRpm(p.provider, Math.min(300, p.rpm + 5))
                            }
                            className="w-6 h-6 rounded border border-zinc-200 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800"
                          >
                            +
                          </button>
                        </div>
                      </div>
                    ))}
                  </div>
                )}

                {setupTab === 'channels' && (
                  <div className="space-y-2 font-mono text-[11px]">
                    <div className="text-zinc-500 dark:text-zinc-400">
                      pi-rust ready · {gateway?.entries_count ?? 0} MEMORY.md entries
                    </div>
                    {(gateway?.channels ?? []).map((ch) => (
                      <div
                        key={ch.id}
                        className="flex items-center justify-between py-1 border-b border-zinc-200/70 dark:border-zinc-800/70 last:border-0"
                      >
                        <div className="min-w-0 pr-2">
                          <div className="font-semibold text-zinc-950 dark:text-white">
                            {ch.label}
                          </div>
                          <div className="text-[10px] text-zinc-500 dark:text-zinc-400 truncate">
                            {ch.transport}
                          </div>
                        </div>
                        <button
                          type="button"
                          onClick={() => onToggleChannel && void onToggleChannel(ch.id)}
                          className={`px-2.5 py-1 rounded border text-[10px] whitespace-nowrap shrink-0 ${
                            ch.enabled
                              ? 'border-emerald-500/40 bg-emerald-500/10 text-emerald-700 dark:text-emerald-400'
                              : 'border-zinc-200 dark:border-zinc-700 text-zinc-500 dark:text-zinc-400'
                          }`}
                        >
                          {ch.enabled ? 'Connected' : 'Enable'}
                        </button>
                      </div>
                    ))}
                  </div>
                )}

                {setupTab === 'specs' && (
                  <div className="space-y-2 font-mono text-[11px]">
                    {specs.map((spec) => (
                      <div
                        key={spec.spec_id}
                        className="flex items-center justify-between gap-2 py-1 border-b border-zinc-200/70 dark:border-zinc-800/70 last:border-0"
                      >
                        <div className="min-w-0">
                          <div className="font-semibold text-zinc-950 dark:text-white truncate">
                            {spec.title}
                          </div>
                          <div className="text-[10px] text-zinc-500 dark:text-zinc-400">
                            {spec.status} · {spec.sandbox_tier} · sha256:
                            {spec.sha256_digest.slice(0, 8)}
                          </div>
                        </div>
                        <div className="flex items-center gap-1.5 shrink-0">
                          {spec.status === 'draft' && onApproveSpec && (
                            <button
                              type="button"
                              onClick={() => void onApproveSpec(spec.spec_id)}
                              className="px-2 py-1 rounded bg-indigo-600 text-white font-semibold text-[10px]"
                            >
                              Sign
                            </button>
                          )}
                          {onRunSpec && (
                            <button
                              type="button"
                              onClick={() => void onRunSpec(spec.spec_id)}
                              className="px-2 py-1 rounded border border-zinc-200 dark:border-zinc-700 text-[10px] hover:bg-zinc-100 dark:hover:bg-zinc-800"
                            >
                              Run
                            </button>
                          )}
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )}

            {/* COMPACT LAYOUT (Idle / Active Screenshot Match) */}
            {layoutMode === 'compact' ? (
              <div>
                {!hasActive && waitingCheckpoints.length === 0 ? (
                  /* 01. COMPACT IDLE VIEW */
                  <div className="divide-y divide-zinc-200 dark:divide-zinc-800">
                    {/* Collapsed Orchestration Strip */}
                    <div className="px-4 py-2.5 flex items-center justify-between text-[11px]">
                      <span className="font-semibold text-zinc-950 dark:text-white">
                        Orchestration
                      </span>
                      <span className="inline-flex items-center gap-1 font-mono text-zinc-500 dark:text-zinc-400">
                        <ChevronRight className="w-3 h-3" />
                        <span>Idle</span>
                      </span>
                    </div>

                    {/* Managed Jobs */}
                    <div className="px-4 py-3 space-y-2">
                      <div className="text-[11px] font-semibold text-zinc-950 dark:text-white">
                        Managed Jobs
                      </div>
                      <ul className="space-y-1.5 text-[11.5px]">
                        {managedJobs.slice(0, 4).map((job) => {
                          const isPaused = Boolean(job.paused);
                          const isCrashed = job.health === 'crashed';
                          const statusWord = isPaused
                            ? 'Paused'
                            : isCrashed
                              ? 'Crashed'
                              : job.health === 'running'
                                ? 'Running'
                                : 'Active';
                          return (
                            <li
                              key={job.name}
                              className="flex items-center justify-between gap-2"
                            >
                              <span className="flex items-center gap-2 min-w-0">
                                <Terminal className="w-3.5 h-3.5 text-zinc-400 shrink-0" />
                                <span className="text-zinc-800 dark:text-zinc-200 truncate">
                                  {job.name}
                                </span>
                              </span>
                              <span className="flex items-center gap-2 shrink-0 font-mono text-[11px]">
                                <span
                                  className={`inline-flex items-center gap-1.5 ${
                                    isPaused
                                      ? 'text-amber-600 dark:text-amber-400'
                                      : isCrashed
                                        ? 'text-red-600 dark:text-red-400'
                                        : 'text-emerald-600 dark:text-emerald-400'
                                  }`}
                                >
                                  <span
                                    className={`w-2 h-2 rounded-full ${
                                      isPaused
                                        ? 'bg-amber-500'
                                        : isCrashed
                                          ? 'bg-red-500'
                                          : 'bg-emerald-500'
                                    }`}
                                  />
                                  <span>{statusWord}</span>
                                </span>
                                {onRunJob && (
                                  <button
                                    type="button"
                                    disabled={busy}
                                    onClick={() => void onRunJob(job.name)}
                                    title={`Run ${job.name}`}
                                    className="text-zinc-400 hover:text-zinc-950 dark:hover:text-white"
                                  >
                                    <Play className="w-3 h-3" />
                                  </button>
                                )}
                                {onToggleJob && (
                                  <button
                                    type="button"
                                    disabled={busy}
                                    onClick={() => void onToggleJob(job.name)}
                                    title={isPaused ? 'Resume job' : 'Pause job'}
                                    className="text-zinc-400 hover:text-zinc-950 dark:hover:text-white"
                                  >
                                    <Settings className="w-3 h-3" />
                                  </button>
                                )}
                              </span>
                            </li>
                          );
                        })}
                      </ul>
                    </div>

                    {/* Read-Only Host Cron */}
                    <div className="px-4 py-3 space-y-2">
                      <div className="text-[11px] font-semibold text-zinc-950 dark:text-white">
                        Read-Only Host Cron
                      </div>
                      <ul className="space-y-1.5 text-[11px] font-mono">
                        {readOnlyHostJobs.slice(0, 4).map((job) => {
                          const isRunningCron = job.health === 'running';
                          return (
                            <li
                              key={job.name}
                              className="flex items-center justify-between gap-2"
                            >
                              <span className="text-zinc-700 dark:text-zinc-300 truncate">
                                <span className="text-zinc-400">{job.schedule}</span> {job.name}
                              </span>
                              <span
                                className={`inline-flex items-center gap-1.5 shrink-0 ${
                                  isRunningCron
                                    ? 'text-emerald-600 dark:text-emerald-400'
                                    : 'text-amber-600 dark:text-amber-400'
                                }`}
                              >
                                <span
                                  className={`w-2 h-2 rounded-full ${
                                    isRunningCron ? 'bg-emerald-500' : 'bg-amber-500'
                                  }`}
                                />
                                <span>{isRunningCron ? 'Running' : 'Scheduled'}</span>
                              </span>
                            </li>
                          );
                        })}
                      </ul>
                    </div>

                    {/* Compact Monospace Recent Sessions */}
                    <div className="px-4 py-3 space-y-2">
                      <div className="text-[11px] font-semibold text-zinc-950 dark:text-white">
                        Recent Sessions
                      </div>
                      <ul className="space-y-1 font-mono text-[10.5px] tabular-nums">
                        {snap.sessions.slice(0, 4).map((s) => (
                          <li
                            key={s.id}
                            className="flex items-center justify-between gap-2 text-zinc-600 dark:text-zinc-300"
                          >
                            <span className="truncate">
                              {clockFull(s.ts)} -&gt; {dur(s.duration_s)}{' '}
                              <span
                                className={
                                  s.state === 'done'
                                    ? 'text-emerald-600 dark:text-emerald-400'
                                    : 'text-amber-600 dark:text-amber-400'
                                }
                              >
                                [{s.state === 'done' ? 'OK' : s.state.toUpperCase()}]
                              </span>
                            </span>
                            <span className="text-zinc-400 shrink-0 truncate max-w-[110px]">
                              {s.worker}
                            </span>
                          </li>
                        ))}
                      </ul>
                    </div>
                  </div>
                ) : (
                  /* 02. COMPACT ACTIVE SWARM VIEW */
                  <div className="divide-y divide-zinc-200 dark:divide-zinc-800">
                    {/* Horizontal Caller -> Router -> Workers Topology */}
                    <div className="p-4 space-y-3">
                      <div className="grid grid-cols-[90px_28px_72px_28px_1fr] items-center gap-0">
                        <div className="space-y-1.5 min-w-0">
                          {(activeCallers.length > 0 ? activeCallers : [['caller', 1]]).map(
                            ([caller]) => (
                              <div
                                key={caller}
                                className="px-2 py-1.5 rounded-md border border-zinc-200 dark:border-zinc-700 bg-zinc-50 dark:bg-[#18181B] text-[10.5px] font-mono text-zinc-800 dark:text-zinc-200 truncate text-center"
                              >
                                {caller}
                              </div>
                            )
                          )}
                        </div>
                        <svg width="28" height="16" viewBox="0 0 28 16" aria-hidden="true">
                          <path
                            d="M0 8 C10 8, 18 8, 28 8"
                            stroke="currentColor"
                            strokeWidth="1.4"
                            fill="none"
                            className="text-indigo-500 lb-flow"
                          />
                        </svg>
                        <div className="px-2 py-1.5 rounded-md border border-indigo-500/40 bg-indigo-500/10 text-center font-mono">
                          <div className="text-[10.5px] font-semibold text-indigo-600 dark:text-indigo-400">
                            Router
                          </div>
                        </div>
                        <svg width="28" height="16" viewBox="0 0 28 16" aria-hidden="true">
                          <path
                            d="M0 8 C10 8, 18 8, 28 8"
                            stroke="currentColor"
                            strokeWidth="1.4"
                            fill="none"
                            className="text-indigo-500 lb-flow"
                          />
                        </svg>
                        <div className="space-y-1.5 min-w-0">
                          {(snap.workers_live.length > 0
                            ? snap.workers_live.slice(0, 3)
                            : []
                          ).map((w) => (
                            <div
                              key={w.pid}
                              className="px-2.5 py-1.5 rounded-md border border-zinc-200 dark:border-zinc-700 bg-zinc-50 dark:bg-[#18181B] space-y-1 font-mono"
                            >
                              <div className="flex items-center justify-between gap-1.5 text-[10.5px]">
                                <span className="font-semibold text-zinc-950 dark:text-white truncate">
                                  {w.worker}
                                </span>
                                <span className="text-amber-600 dark:text-amber-400 shrink-0">
                                  Active
                                </span>
                                <button
                                  type="button"
                                  onClick={() => void onKillWorker(w.pid)}
                                  className="text-[10px] text-red-600 dark:text-red-400 hover:underline shrink-0"
                                >
                                  Kill {w.pid}
                                </button>
                              </div>
                              <div className="flex items-center gap-3 text-[9.5px] text-zinc-500 dark:text-zinc-400">
                                <span className="inline-flex items-center gap-1">
                                  <Shield className="w-2.5 h-2.5 text-emerald-500" />
                                  <span>{sandbox?.seatbelt_available ? 'Seatbelt' : 'Local'}</span>
                                </span>
                                <span className="inline-flex items-center gap-1">
                                  <Cpu className="w-2.5 h-2.5 text-indigo-400" />
                                  <span>{sandbox?.docker_available ? 'Docker' : 'Direct'}</span>
                                </span>
                              </div>
                            </div>
                          ))}
                          {snap.workers_live.length === 0 && (
                            <div className="px-2.5 py-1.5 rounded-md border border-indigo-500/40 bg-indigo-500/5 text-[10.5px] font-mono text-indigo-600 dark:text-indigo-400">
                              Checkpoint awaiting approval
                            </div>
                          )}
                        </div>
                      </div>

                      {/* Side-by-Side RAM Disk Usage & RPM Headroom */}
                      <div className="grid grid-cols-2 gap-3 pt-1 font-mono tabular-nums">
                        <div className="space-y-1">
                          <div className="flex items-center justify-between text-[10px]">
                            <span className="text-zinc-500 dark:text-zinc-400">RAM Disk Usage</span>
                            <span className="text-zinc-800 dark:text-zinc-200">
                              {ramUsedGb.toFixed(1)} / {ramTotalGb.toFixed(0)} GB
                            </span>
                          </div>
                          <div className="h-2 rounded-full bg-zinc-200 dark:bg-zinc-800 overflow-hidden">
                            <div
                              className={`h-full ${
                                ramPct > 85
                                  ? 'bg-red-500'
                                  : ramPct > 70
                                    ? 'bg-amber-500'
                                    : 'bg-emerald-500'
                              }`}
                              style={{ width: `${Math.min(100, Math.round(ramPct))}%` }}
                            />
                          </div>
                        </div>

                        <div className="space-y-1">
                          <div className="flex items-center justify-between text-[10px]">
                            <span className="inline-flex items-center gap-1 text-zinc-500 dark:text-zinc-400">
                              <Gauge className="w-3 h-3 text-emerald-500" />
                              <span>RPM Headroom</span>
                            </span>
                            <span className="text-zinc-800 dark:text-zinc-200">
                              {rpmHeadroom} / {rpmTotalCap} RPM
                            </span>
                          </div>
                          <div className="h-2 rounded-full bg-zinc-200 dark:bg-zinc-800 overflow-hidden">
                            <div
                              className="h-full bg-emerald-500"
                              style={{ width: `${rpmPct}%` }}
                            />
                          </div>
                        </div>
                      </div>

                      {/* Setup / Keys Quick Actions */}
                      <div className="flex items-center justify-center gap-2 pt-0.5 font-mono text-[10.5px]">
                        <button
                          type="button"
                          onClick={() => {
                            setSetupTab('specs');
                            setSetupOpen(true);
                          }}
                          className="px-3 py-1 rounded-md border border-zinc-200 dark:border-zinc-700 bg-zinc-50 dark:bg-[#18181B] text-zinc-700 dark:text-zinc-200 hover:bg-zinc-100 dark:hover:bg-zinc-800 whitespace-nowrap shrink-0"
                        >
                          Setup
                        </button>
                        <button
                          type="button"
                          onClick={() => {
                            setSetupTab('keys');
                            setSetupOpen(true);
                          }}
                          className="px-3 py-1 rounded-md border border-zinc-200 dark:border-zinc-700 bg-zinc-50 dark:bg-[#18181B] text-zinc-700 dark:text-zinc-200 hover:bg-zinc-100 dark:hover:bg-zinc-800 whitespace-nowrap shrink-0"
                        >
                          Keys
                        </button>
                      </div>
                    </div>

                    {/* Human Checkpoint Inline Actions (if any graph paused) */}
                    {waitingCheckpoints.map((exec) => (
                      <div
                        key={exec.execution_id}
                        className="px-4 py-2.5 bg-indigo-50/70 dark:bg-indigo-950/30 flex items-center justify-between gap-2 text-[11px] font-mono"
                      >
                        <span className="inline-flex items-center gap-1.5 text-indigo-700 dark:text-indigo-300 truncate">
                          <PauseCircle className="w-3.5 h-3.5 shrink-0" />
                          <span className="truncate">
                            {exec.waiting_checkpoint?.label ?? exec.graph_name}
                          </span>
                        </span>
                        {onResumeGraph && (
                          <div className="flex items-center gap-1.5 shrink-0">
                            <button
                              type="button"
                              disabled={busy}
                              onClick={() =>
                                void onResumeGraph(exec.graph_id, exec.execution_id, 'approve')
                              }
                              className="px-2 py-0.5 rounded bg-emerald-600 text-white text-[10px] font-semibold inline-flex items-center gap-1"
                            >
                              <CheckCircle2 className="w-3 h-3" />
                              <span>Approve</span>
                            </button>
                            <button
                              type="button"
                              disabled={busy}
                              onClick={() =>
                                void onResumeGraph(exec.graph_id, exec.execution_id, 'reject')
                              }
                              className="px-2 py-0.5 rounded border border-red-300 dark:border-red-800 text-red-600 dark:text-red-400 text-[10px] inline-flex items-center gap-1"
                            >
                              <XCircle className="w-3 h-3" />
                              <span>Reject</span>
                            </button>
                          </div>
                        )}
                      </div>
                    ))}

                    {/* Live Sessions */}
                    <div className="px-4 py-3 space-y-2">
                      <div className="text-[11px] font-semibold text-zinc-950 dark:text-white">
                        Live Sessions
                      </div>
                      <ul className="space-y-1.5 text-[11px] font-mono tabular-nums">
                        {snap.sessions.slice(0, 4).map((s) => {
                          const active = isRunning(s);
                          return (
                            <li
                              key={s.id}
                              className="flex items-center justify-between gap-2"
                            >
                              <span className="text-zinc-800 dark:text-zinc-200 truncate">
                                {s.prompt}
                              </span>
                              <span className="flex items-center gap-2 shrink-0 text-[10.5px]">
                                {s.cognitive_mode && (
                                  <span className="text-zinc-400 dark:text-zinc-500">
                                    {s.cognitive_mode}
                                  </span>
                                )}
                                <span className="text-zinc-400">{ago(s.ts)}</span>
                                <span
                                  className={
                                    active
                                      ? 'text-amber-600 dark:text-amber-400 font-semibold'
                                      : s.state === 'done'
                                        ? 'text-emerald-600 dark:text-emerald-400'
                                        : 'text-red-600 dark:text-red-400'
                                  }
                                >
                                  {active ? 'Active' : s.state === 'done' ? 'Verified' : s.state}
                                </span>
                              </span>
                            </li>
                          );
                        })}
                      </ul>
                    </div>
                  </div>
                )}
              </div>
            ) : (
              /* CLASSIC LAYOUT (Existing Stats-style detailed popover) */
              <>
                {/* Stat Strip */}
                <div className="px-5 py-3 border-b border-zinc-200 dark:border-zinc-800 bg-zinc-50/70 dark:bg-[#18181B]/45 grid grid-cols-5 gap-3 font-mono tabular-nums text-[10.5px]">
                  <div>
                    <div className="text-zinc-400 dark:text-zinc-500">Workers</div>
                    <div className="font-semibold text-zinc-950 dark:text-white mt-0.5">
                      {running.length}/{watchdog?.max_concurrent_workers ?? 8}
                    </div>
                  </div>
                  <div>
                    <div className="text-zinc-400 dark:text-zinc-500">RAM · Disk</div>
                    <div
                      className={`font-semibold mt-0.5 ${
                        watchdog?.memory_pressure === 'critical'
                          ? 'text-red-600 dark:text-red-400'
                          : watchdog?.memory_pressure === 'warn'
                            ? 'text-amber-600 dark:text-amber-400'
                            : 'text-zinc-950 dark:text-white'
                      }`}
                    >
                      {watchdog
                        ? `${watchdog.ram_used_pct.toFixed(0)}% · ${watchdog.free_disk_gb.toFixed(0)}G`
                        : '54% · 325G'}
                    </div>
                  </div>
                  <div>
                    <div className="text-zinc-400 dark:text-zinc-500">Sandbox</div>
                    <div className="font-semibold text-emerald-600 dark:text-emerald-400 mt-0.5 truncate">
                      {sandbox?.default_local_tier ?? 'seatbelt'}
                    </div>
                  </div>
                  <div>
                    <div className="text-zinc-400 dark:text-zinc-500">5h Burst</div>
                    <div className="font-semibold text-zinc-950 dark:text-white mt-0.5">
                      {watchdog
                        ? `${watchdog.subscription_burst_used}/${watchdog.subscription_burst_cap}`
                        : '2/45'}
                    </div>
                  </div>
                  <div>
                    <div className="text-zinc-400 dark:text-zinc-500">Success</div>
                    <div className="font-semibold text-zinc-950 dark:text-white mt-0.5">
                      {successPct == null ? '—' : `${successPct.toFixed(0)}%`}
                    </div>
                  </div>
                </div>

                {watchdog?.paused_reason && (
                  <div className="px-5 py-2.5 border-b border-red-200 dark:border-red-900/60 bg-red-50 dark:bg-red-950/40 text-[11px] font-mono text-red-700 dark:text-red-300">
                    Watchdog Alert: {watchdog.paused_reason}
                  </div>
                )}

                {/* Graph Section */}
                <div className="px-5 py-4 border-b border-zinc-200 dark:border-zinc-800">
                  {!hasActive ? (
                    <div className="flex items-center justify-between text-[11px] font-mono text-zinc-500 dark:text-zinc-400 py-0.5">
                      <span>Router idle · {specs.length} specs ready</span>
                      <span>
                        {sandbox?.seatbelt_available ? 'Seatbelt' : 'Local'} ·{' '}
                        {sandbox?.docker_available ? 'Docker ready' : 'Docker off'}
                      </span>
                    </div>
                  ) : (
                    <div className="space-y-3">
                      <div className="grid grid-cols-[1fr_36px_auto_36px_1fr] items-center gap-0">
                        <div className="space-y-1.5">
                          {activeCallers.map(([c, n]) => (
                            <div
                              key={c}
                              className="px-2.5 py-1.5 rounded-lg border border-zinc-200 dark:border-zinc-700 bg-zinc-50 dark:bg-[#18181B] flex items-center justify-between text-[11px] font-mono"
                            >
                              <span className="text-zinc-700 dark:text-zinc-200 truncate">{c}</span>
                              <span className="text-zinc-400 tabular-nums">{n}</span>
                            </div>
                          ))}
                        </div>
                        <svg
                          width="36"
                          height="12"
                          viewBox="0 0 36 12"
                          className="justify-self-center text-indigo-500"
                          aria-hidden="true"
                        >
                          <path
                            d="M0 6 H36"
                            stroke="currentColor"
                            strokeOpacity={0.75}
                            strokeWidth={1.4}
                            fill="none"
                            className="lb-flow"
                          />
                        </svg>
                        <div className="px-3.5 py-2 rounded-lg border border-indigo-500/40 bg-indigo-500/10 text-center font-mono">
                          <div className="text-[11px] font-semibold text-indigo-600 dark:text-indigo-400">
                            Router
                          </div>
                          <div className="text-[10px] text-indigo-600/80 dark:text-indigo-300/80 tabular-nums">
                            {running.length} active
                            {swarm && swarm.queued_count > 0 ? ` · ${swarm.queued_count} queued` : ''}
                          </div>
                        </div>
                        <svg
                          width="36"
                          height="12"
                          viewBox="0 0 36 12"
                          className="justify-self-center text-indigo-500"
                          aria-hidden="true"
                        >
                          <path
                            d="M0 6 H36"
                            stroke="currentColor"
                            strokeOpacity={0.75}
                            strokeWidth={1.4}
                            fill="none"
                            className="lb-flow"
                          />
                        </svg>
                        <div className="space-y-1.5">
                          {snap.workers_live.slice(0, 4).map((w) => (
                            <div
                              key={w.pid}
                              className="px-2.5 py-1.5 rounded-lg border border-zinc-200 dark:border-zinc-700 bg-zinc-50 dark:bg-[#18181B] flex items-center justify-between gap-1.5 text-[11px] font-mono"
                            >
                              <span className="text-zinc-950 dark:text-zinc-100 truncate">
                                {w.worker}
                              </span>
                              <button
                                type="button"
                                onClick={() => void onKillWorker(w.pid)}
                                className="text-[10px] text-red-600 dark:text-red-400 hover:underline shrink-0"
                              >
                                Kill
                              </button>
                            </div>
                          ))}
                          {snap.workers_live.length > 4 && (
                            <div className="text-[10px] font-mono text-zinc-500 text-right tabular-nums">
                              +{snap.workers_live.length - 4} more running
                            </div>
                          )}
                        </div>
                      </div>

                      {swarm && swarm.active_leases.some((l) => l.lease_state === 'active') && (
                        <div className="text-[10px] font-mono text-zinc-500 dark:text-zinc-400 flex items-center justify-between pt-1.5 border-t border-zinc-200/70 dark:border-zinc-800/70">
                          <span>
                            PathLeases:{' '}
                            {swarm.active_leases.filter((l) => l.lease_state === 'active').length}
                          </span>
                          <span>Merge Queue: {swarm.merge_queue.length}</span>
                        </div>
                      )}
                    </div>
                  )}
                </div>

                {/* Sessions Stream */}
                <div className="px-5 py-4 space-y-3">
                  <div className="flex items-center justify-between gap-2 text-[11px]">
                    <span className="font-semibold text-zinc-950 dark:text-white">
                      Recent Sessions
                    </span>
                    <div className="flex items-center gap-1 p-0.5 rounded-md bg-zinc-100 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800 font-mono text-[10px]">
                      {(
                        [
                          ['all', `all ${snap.sessions.length}`],
                          ['active', `run ${running.length}`],
                          ['blocked', `warn ${blocked.length}`],
                          ['done', `done ${done.length}`],
                        ] as const
                      ).map(([key, label]) => (
                        <button
                          key={key}
                          type="button"
                          onClick={() => setFilter(key)}
                          className={`px-2 py-0.5 rounded transition-colors ${
                            filter === key
                              ? 'bg-white dark:bg-zinc-800 text-zinc-950 dark:text-white font-semibold'
                              : 'text-zinc-500 dark:text-zinc-400'
                          }`}
                        >
                          {label}
                        </button>
                      ))}
                    </div>
                  </div>

                  {visibleSessions.length === 0 ? (
                    <div className="py-3 text-center text-[11px] font-mono text-zinc-500 dark:text-zinc-400">
                      No sessions matching filter.
                    </div>
                  ) : (
                    <ul className="divide-y divide-zinc-200 dark:divide-zinc-800">
                      {visibleSessions.map((s) => {
                        const open = openId === s.id;
                        const active = isRunning(s);
                        return (
                          <li key={s.id} className="py-2.5 first:pt-0 last:pb-0">
                            <button
                              type="button"
                              onClick={() => setOpenId(open ? null : s.id)}
                              className="w-full text-left flex items-start justify-between gap-3"
                            >
                              <div className="min-w-0 flex-1 space-y-0.5">
                                <div className="flex flex-wrap items-center gap-x-1.5 text-[10.5px] font-mono text-zinc-500 dark:text-zinc-400">
                                  <span className="tabular-nums">{clock(s.ts)}</span>
                                  <span aria-hidden="true">·</span>
                                  <span className="font-semibold text-zinc-950 dark:text-zinc-200">
                                    {s.caller ?? 'shell'}
                                  </span>
                                  <span aria-hidden="true">→</span>
                                  <span className="font-semibold text-zinc-700 dark:text-zinc-300">
                                    {s.worker}
                                  </span>
                                  {s.cognitive_mode && (
                                    <>
                                      <span aria-hidden="true">·</span>
                                      <span className="text-indigo-600 dark:text-indigo-400">
                                        {s.cognitive_mode}
                                      </span>
                                    </>
                                  )}
                                  {s.sandbox_tier && (
                                    <>
                                      <span aria-hidden="true">·</span>
                                      <span>{s.sandbox_tier}</span>
                                    </>
                                  )}
                                  {(s.stall_count ?? 0) > 0 && (
                                    <>
                                      <span aria-hidden="true">·</span>
                                      <span className="text-amber-600 dark:text-amber-400">
                                        {s.stall_count} stall
                                      </span>
                                    </>
                                  )}
                                  {s.escalation_from && (
                                    <>
                                      <span aria-hidden="true">·</span>
                                      <span className="text-indigo-600 dark:text-indigo-400">
                                        escalated from {s.escalation_from}
                                      </span>
                                    </>
                                  )}
                                </div>
                                <p className="text-[12px] text-zinc-800 dark:text-zinc-200 truncate">
                                  {s.prompt}
                                </p>
                              </div>

                              <div className="text-right font-mono text-[10.5px] shrink-0 tabular-nums">
                                <div
                                  className={
                                    active
                                      ? 'text-indigo-600 dark:text-indigo-400 font-semibold'
                                      : s.state === 'done'
                                        ? 'text-emerald-600 dark:text-emerald-400'
                                        : 'text-red-600 dark:text-red-400'
                                  }
                                >
                                  {s.state}
                                </div>
                                <div className="text-zinc-400 dark:text-zinc-500">
                                  {dur(s.duration_s)} · {ago(s.ts)}
                                </div>
                              </div>
                            </button>

                            {open && (
                              <div className="mt-2 pt-2 border-t border-zinc-200/70 dark:border-zinc-800/70 space-y-1.5 text-[11px] font-mono">
                                {s.cooked && (
                                  <div className="text-zinc-600 dark:text-zinc-400">
                                    skill: {s.cooked.selected_skill} · hook: {s.cooked.selected_hook}{' '}
                                    · gate: {s.cooked.gate_policy}
                                  </div>
                                )}
                                {s.output && (
                                  <div className="p-2 rounded bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800 text-zinc-700 dark:text-zinc-300">
                                    {s.output}
                                  </div>
                                )}
                                {(s.steps ?? []).length > 0 && (
                                  <div className="space-y-0.5 text-[10px] text-zinc-500 dark:text-zinc-400">
                                    {(s.steps ?? []).map((st, idx) => (
                                      <div key={idx} className="flex gap-2">
                                        <span className="tabular-nums">{clock(st.ts)}</span>
                                        <span
                                          className={
                                            st.tone === 'warn'
                                              ? 'text-amber-600 dark:text-amber-400'
                                              : st.tone === 'done'
                                                ? 'text-emerald-600 dark:text-emerald-400'
                                                : 'text-zinc-700 dark:text-zinc-300'
                                          }
                                        >
                                          {st.title}
                                        </span>
                                      </div>
                                    ))}
                                  </div>
                                )}
                              </div>
                            )}
                          </li>
                        );
                      })}
                    </ul>
                  )}
                </div>
              </>
            )}

            {/* Popover Footer */}
            <div className="px-4 py-2.5 border-t border-zinc-200 dark:border-zinc-800 bg-zinc-50/70 dark:bg-[#18181B]/45 flex items-center justify-between text-[10.5px] font-mono text-zinc-500 dark:text-zinc-400">
              <span>~/.lingonberry/config.json</span>
              <span className="tabular-nums">
                {snap.system.app_ram_gb != null
                  ? `menubar ${snap.system.app_ram_gb.toFixed(2)} GB`
                  : 'SwiftUI + Rust'}
              </span>
            </div>
          </div>
        </div>
      )}
    </section>
  );
};
