import React, { useMemo, useState } from 'react';
import {
  ArrowRight,
  ArrowUpRight,
  Copy,
  Download,
  GitFork,
  Terminal,
} from 'lucide-react';
import type { RouterRuntimeState } from '../lib/routerClient';
import { MacDmgInstallerCard } from './MacDmgInstallerCard';
import { MenuBarGiga } from './MenuBarGiga';
import idleMockupImg from '../../assets/images/menubar_idle_preview_1795822249074.jpg';
import activeMockupImg from '../../assets/images/menubar_active_preview_1795822249329.jpg';

export type MatrixScope = 'all' | 'runtime' | 'quality';

interface WebsiteLandingProps {
  state: RouterRuntimeState;
  busy: boolean;
  onShowToast: (msg: string) => void;
  onOpenTelemetryModal: () => void;
  onOpenArchModal: () => void;
  onOpenDownloadModal: () => void;
  onNavigateTab: (tab: 'overview' | 'setup' | 'menubar' | 'swarm' | 'specs' | 'docs') => void;
  onRefresh: () => Promise<void> | void;
  onRoute: (params: { prompt: string; caller: string; worktree: boolean }) => Promise<void> | void;
  onRun: (params: {
    prompt: string;
    caller: string;
    worktree: boolean;
    simulate_fault: 'none' | '429' | 'truncated' | 'gate-escalate';
    live_api: boolean;
  }) => Promise<void> | void;
  onFanout: (params: { prompt: string; caller: string; worktree: boolean }) => Promise<void> | void;
  onSetIdle: () => Promise<void> | void;
  onApproveSpec: (specId: string) => Promise<void> | void;
  onRunSpec: (specId: string) => Promise<void> | void;
  onToggleChannel: (id: string) => Promise<void> | void;
  onKillWorker: (pid: number) => Promise<void> | void;
  onResetKey: (name: string) => Promise<void> | void;
  onAdjustProviderRpm: (provider: string, nextRpm: number) => Promise<void> | void;
  onToggleJob: (name: string) => Promise<void> | void;
  onRunJob: (name: string) => Promise<void> | void;
  onHealJob: (name: string) => Promise<void> | void;
  onResumeGraph?: (
    graphId: string,
    executionId: string,
    action: 'approve' | 'reject',
    note?: string
  ) => Promise<void> | void;
}

const MATRIX_ROWS: Array<{
  id: string;
  scope: 'runtime' | 'quality';
  name: string;
  subtitle: string;
  arch: string;
  targetPath: string;
  command: string;
  stage: string;
}> = [
  {
    id: 'macos-rust-core',
    scope: 'runtime',
    name: 'Rust Core Daemon (lingonberry-core)',
    subtitle: 'SQLite WAL + FTS5 brief (<1.5 KB), 5-tool MCP server, Keychain proxy, Worktree & Gate runner',
    arch: 'arm64 / x86_64',
    targetPath: 'core/',
    command: 'cd core && cargo test --locked && cargo build --release --locked',
    stage: 'Bundled',
  },
  {
    id: 'macos-swift-bar',
    scope: 'runtime',
    name: 'SwiftUI Menu Bar + Dashboard Window',
    subtitle: 'Native macOS 14+ popover, resizable Dashboard, Launch at Login & auto-init core supervisor',
    arch: 'arm64 / x86_64',
    targetPath: 'ui/macos-swift/',
    command: 'cd ui/macos-swift && swift test && swift build -c release',
    stage: 'Bundled',
  },
  {
    id: 'macos-dmg-cask',
    scope: 'runtime',
    name: 'Standalone .app / .dmg & Homebrew Cask',
    subtitle: 'Self-contained Lingonberry Router.app (tray + core in Contents/MacOS/) with zero PATH setup',
    arch: 'macOS 14+',
    targetPath: 'packaging/',
    command: './scripts/build_mac_app.sh --install --dmg',
    stage: 'Installer',
  },
  {
    id: 'selection-evals',
    scope: 'quality',
    name: 'Selection & Abstention Evals (Promptfoo + FTS5)',
    subtitle: '32 positive queries + 12 casual no-skill prompts + live NIM nemotron-3.5-rerank-1b CLI hook',
    arch: 'Python + Promptfoo',
    targetPath: 'evals/',
    command: 'bash evals/run_promptfoo.sh',
    stage: 'Verified',
  },
];

const AGENT_BOOTSTRAP_PROMPT = `Bootstrap Lingonberry Router cleanly on macOS from the repository root:
1. Verify cargo, rustc, swift, and git (plus optional sandbox-exec / docker / ollama).
2. Run ./scripts/build_mac_app.sh --install --dmg so lingonberry-core + Lingonberry Router.app + dist/Lingonberry-Router.dmg build and install into /Applications.
3. Open "/Applications/Lingonberry Router.app" (auto-creates ~/.lingonberry, api.token, starter harness, and starts 127.0.0.1:8799).
4. Verify selection quality with: lingonberry-core brief "fix flaky sqlite concurrency" && bash evals/run_promptfoo.sh.
5. Add API keys via Menu Bar -> Setup -> Keys (stored in macOS Keychain); optionally wire 5-tool MCP + UserPromptSubmit hook in Setup -> Self-Config.`;

function previewCompactBrief(prompt: string) {
  const lower = prompt.trim().toLowerCase();
  const trivialChat =
    lower.length < 18 ||
    /^(hi|hello|thanks|ok|what time|convert |what is \d+|who won|why is the sky|tell me a joke)/.test(
      lower
    );

  if (trivialChat) {
    return {
      abstained: true,
      assetName: 'none (abstained cleanly)',
      assetKind: 'abstain',
      bytes: 92,
      gate: 'none',
      worker: 'bypassed (0 extra tokens)',
    };
  }

  const isSec = /\b(security|secret|key|auth|audit|token|seatbelt|sandbox)\b/.test(lower);
  const isDebug = /\b(bug|fix|error|fail|crash|flaky|debug|race|deadlock)\b/.test(lower);
  const isHook = /\b(hook|userpromptsubmit|pre-commit|lint)\b/.test(lower);
  const isLoop = /\b(loop|ralph|fanout|parallel|worktree|swarm)\b/.test(lower);
  const isSwift = /\b(swiftui|menubar|menu bar|dmg|popover|macos)\b/.test(lower);

  const assetName = isSwift
    ? 'swiftui-menubar-mac'
    : isHook
      ? 'user-prompt-brief'
      : isSec
        ? 'security-gitleaks-audit'
        : isLoop
          ? 'fanout-parallel'
          : isDebug
            ? 'systematic-debugging'
            : 'architecture-first-build';

  const assetKind = isHook ? 'hook' : isLoop ? 'loop' : isSec || isDebug ? 'skill' : 'command';
  const gate = isSec ? 'gitleaks' : isDebug ? 'test' : 'build';
  const worker = isSec || isLoop ? 'pi:nim (rerank tie-check)' : 'pi:groq / pi:nim';

  return {
    abstained: false,
    assetName,
    assetKind,
    bytes: 418,
    gate,
    worker,
  };
}

export const WebsiteLanding: React.FC<WebsiteLandingProps> = ({
  state,
  busy,
  onShowToast,
  onOpenTelemetryModal,
  onOpenArchModal,
  onOpenDownloadModal,
  onNavigateTab,
  onRefresh,
  onRoute,
  onRun,
  onFanout,
  onSetIdle,
  onApproveSpec,
  onRunSpec,
  onToggleChannel,
  onKillWorker,
  onResetKey,
  onAdjustProviderRpm,
  onToggleJob,
  onRunJob,
  onHealJob,
  onResumeGraph,
}) => {
  const [matrixFilter, setMatrixFilter] = useState<MatrixScope>('all');
  const [brainPrompt, setBrainPrompt] = useState(
    'Refactor auth token middleware in core/src/server.rs and run cargo test'
  );
  const [emblemFallback, setEmblemFallback] = useState(false);
  const [idleFallback, setIdleFallback] = useState(false);
  const [activeFallback, setActiveFallback] = useState(false);

  const dmgBuildSnippet = './scripts/build_mac_app.sh --install --dmg';
  const cleanResetSnippet =
    'pkill -f lingonberry-core || true; rm -rf ~/.lingonberry "/Applications/Lingonberry Router.app"';

  const copyText = async (text: string, label: string) => {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      // Clipboard fallback still notifies user.
    }
    onShowToast(label);
  };

  const briefPreview = useMemo(() => previewCompactBrief(brainPrompt), [brainPrompt]);

  const filteredMatrixRows = useMemo(
    () =>
      MATRIX_ROWS.filter((row) => matrixFilter === 'all' || row.scope === matrixFilter),
    [matrixFilter]
  );

  const watchdog = state.snapshot.watchdog;
  const specsCount = state.snapshot.specs?.length ?? 0;

  return (
    <div className="flex flex-col gap-20 pb-16">
      {/* HERO SECTION */}
      <section className="grid grid-cols-1 lg:grid-cols-12 gap-10 items-stretch pt-2">
        <div className="lg:col-span-6 flex flex-col justify-between gap-8">
          <div className="space-y-5">
            <div className="flex items-center gap-3.5">
              {!emblemFallback ? (
                <img
                  src="/assets/lingonberry-emblem.png"
                  alt="Lingonberry Router emblem"
                  referrerPolicy="no-referrer"
                  onError={() => setEmblemFallback(true)}
                  className="w-11 h-11 object-contain shrink-0"
                />
              ) : (
                <div className="w-11 h-11 rounded-xl bg-zinc-900 dark:bg-zinc-800 flex items-center justify-center shrink-0">
                  <GitFork className="w-5 h-5 text-zinc-100" />
                </div>
              )}
              <div className="text-xs font-mono text-zinc-500 dark:text-zinc-400">
                <span className="text-indigo-600 dark:text-indigo-400 font-semibold">
                  Standalone macOS App · Rust Core + SwiftUI
                </span>
                <div className="text-zinc-400 dark:text-zinc-500 mt-0.5">
                  Bundled .dmg · 5 Lean MCP Tools · &lt;1.5 KB Brief
                </div>
              </div>
            </div>

            <h1 className="text-3xl sm:text-[42px] font-semibold tracking-tight text-zinc-950 dark:text-white leading-[1.12] [text-wrap:balance]">
              Keep agent context tiny. Route every task reliably.
            </h1>

            <p className="text-[15px] text-zinc-600 dark:text-zinc-400 leading-relaxed max-w-lg">
              Drag <code className="font-mono text-xs">Lingonberry Router.app</code> to
              Applications—no manual self-config required. Surface only top-3 skills, hooks, commands,
              or loops in under <code className="font-mono text-xs">1.5 KB</code>, lazy-load docs on
              demand, and isolate runs in Seatbelt worktrees.
            </p>

            {/* Quick DMG / Homebrew Copy Strip */}
            <div className="rounded-lg p-1.5 flex items-center justify-between gap-2 bg-white dark:bg-[#111114] border border-zinc-200 dark:border-zinc-800">
              <div className="flex items-center gap-2 pl-3 font-mono text-xs text-zinc-700 dark:text-zinc-200 truncate">
                <span className="text-indigo-600 dark:text-indigo-400 select-none font-semibold">
                  $
                </span>
                <span className="truncate">{dmgBuildSnippet}</span>
              </div>
              <button
                type="button"
                onClick={() => void copyText(dmgBuildSnippet, 'DMG build command copied')}
                className="flex items-center gap-1.5 px-3 py-1.5 rounded-md bg-zinc-100 hover:bg-zinc-200 dark:bg-zinc-800 dark:hover:bg-zinc-700 text-zinc-800 dark:text-white text-[11px] font-mono transition-colors shrink-0"
              >
                <Copy className="w-3 h-3" />
                <span>Copy</span>
              </button>
            </div>

            <div className="flex flex-wrap items-center gap-3 pt-1">
              <button
                type="button"
                onClick={onOpenDownloadModal}
                className="inline-flex items-center gap-2 px-5 py-2.5 rounded-lg bg-zinc-950 hover:bg-zinc-800 dark:bg-zinc-100 dark:hover:bg-white text-white dark:text-zinc-950 font-semibold text-[13px] transition-colors whitespace-nowrap shrink-0"
              >
                <Download className="w-4 h-4" />
                <span>Install macOS .dmg</span>
              </button>

              <button
                type="button"
                onClick={onOpenTelemetryModal}
                className="inline-flex items-center gap-2 px-4 py-2.5 rounded-lg bg-white dark:bg-[#111114] border border-zinc-200 dark:border-zinc-800 text-zinc-900 dark:text-white text-[13px] font-medium hover:bg-zinc-50 dark:hover:bg-zinc-900 transition-colors whitespace-nowrap shrink-0"
              >
                <Terminal className="w-4 h-4 text-zinc-500 dark:text-zinc-400" />
                <span>Telemetry (⌘K)</span>
              </button>

              <button
                type="button"
                onClick={onOpenArchModal}
                className="inline-flex items-center gap-1 px-2 py-2 text-zinc-500 dark:text-zinc-400 hover:text-zinc-950 dark:hover:text-white text-xs font-mono whitespace-nowrap shrink-0"
              >
                <span>Architecture</span>
                <ArrowUpRight className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] font-mono text-zinc-500 dark:text-zinc-400 pt-3 border-t border-zinc-200 dark:border-zinc-800">
            <span>32/32 Eval Top-1</span>
            <span aria-hidden="true">·</span>
            <span>0/12 False Positives</span>
            <span aria-hidden="true">·</span>
            <span>Optional NIM 1B Rerank</span>
          </div>
        </div>

        {/* Right Column: Live Compact Brief & Semantic Playground */}
        <div className="lg:col-span-6 relative rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] p-6 flex flex-col justify-between gap-5 shadow-xs">
          <div className="space-y-4">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-sm font-semibold text-zinc-950 dark:text-white">
                <GitFork className="w-4 h-4 text-indigo-600 dark:text-indigo-400" />
                <span>Compact Brief (&lt;1.5 KB) Playground</span>
              </div>
              <span className="text-[11px] font-mono text-zinc-500 dark:text-zinc-400 tabular-nums">
                {briefPreview.bytes} B payload
              </span>
            </div>

            <textarea
              rows={2}
              value={brainPrompt}
              onChange={(e) => setBrainPrompt(e.target.value)}
              placeholder="Try any coding task or casual prompt like 'what time is it?'…"
              className="w-full p-3 rounded-lg border border-zinc-200 dark:border-zinc-800 bg-zinc-50 dark:bg-[#09090B] text-xs font-mono text-zinc-950 dark:text-zinc-100 focus:outline-none focus:border-indigo-500"
            />

            <dl className="grid grid-cols-2 gap-3 text-xs font-mono">
              <div className="p-3 rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800/80">
                <dt className="text-[10.5px] text-zinc-400">1. Asset Selection</dt>
                <dd
                  className={`font-semibold mt-0.5 truncate ${
                    briefPreview.abstained
                      ? 'text-zinc-500 dark:text-zinc-400'
                      : 'text-indigo-600 dark:text-indigo-400'
                  }`}
                >
                  {briefPreview.assetName}
                </dd>
              </div>
              <div className="p-3 rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800/80">
                <dt className="text-[10.5px] text-zinc-400">2. Kind · Gate</dt>
                <dd className="font-semibold text-zinc-950 dark:text-white mt-0.5 truncate">
                  {briefPreview.assetKind} · {briefPreview.gate}
                </dd>
              </div>
              <div className="p-3 rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800/80">
                <dt className="text-[10.5px] text-zinc-400">3. MCP / Context Load</dt>
                <dd className="text-zinc-800 dark:text-zinc-200 mt-0.5 truncate">
                  {briefPreview.abstained ? '0 B hook output' : 'lazy lb_skill on demand'}
                </dd>
              </div>
              <div className="p-3 rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800/80">
                <dt className="text-[10.5px] text-zinc-400">4. Route Worker</dt>
                <dd className="text-emerald-700 dark:text-emerald-400 font-semibold mt-0.5 truncate">
                  {briefPreview.worker}
                </dd>
              </div>
            </dl>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-2 pt-4 border-t border-zinc-200 dark:border-zinc-800 text-xs font-mono">
            <div className="flex items-center gap-2">
              <button
                type="button"
                disabled={busy || !brainPrompt.trim()}
                onClick={() =>
                  void onRun({
                    prompt: brainPrompt.trim(),
                    caller: 'web:playground',
                    worktree: true,
                    simulate_fault: 'none',
                    live_api: false,
                  })
                }
                className="px-3.5 py-1.5 rounded-lg bg-zinc-950 hover:bg-zinc-800 dark:bg-zinc-100 dark:hover:bg-white text-white dark:text-zinc-950 font-semibold whitespace-nowrap shrink-0 transition-colors"
              >
                Dispatch Free
              </button>
              <button
                type="button"
                onClick={() => setBrainPrompt('what time is it in Tokyo right now?')}
                className="px-3.5 py-1.5 rounded-lg border border-zinc-200 dark:border-zinc-700 text-zinc-700 dark:text-zinc-200 hover:bg-zinc-50 dark:hover:bg-zinc-800 whitespace-nowrap shrink-0"
              >
                Test Abstain
              </button>
            </div>
            <button
              type="button"
              onClick={() => onNavigateTab('setup')}
              className="text-zinc-600 dark:text-zinc-300 hover:text-zinc-950 dark:hover:text-white inline-flex items-center gap-1 whitespace-nowrap shrink-0"
            >
              <span>Setup &amp; Briefs</span>
              <ArrowRight className="w-3 h-3" />
            </button>
          </div>
        </div>
      </section>

      {/* STYLED MACOS DMG INSTALLER SECTION */}
      <section className="space-y-5" id="install-dmg">
        <div className="flex flex-col md:flex-row md:items-end justify-between gap-4">
          <div className="space-y-1">
            <div className="text-xs font-mono text-indigo-600 dark:text-indigo-400 font-medium">
              Simple macOS Distribution
            </div>
            <h2 className="text-2xl sm:text-3xl font-semibold text-zinc-950 dark:text-white tracking-tight">
              Install Lingonberry Router as a standalone .dmg
            </h2>
          </div>
          <span className="text-xs font-mono text-zinc-500 dark:text-zinc-400">
            Zero PATH exports · Optional Setup wiring · Launch at Login built in
          </span>
        </div>

        <MacDmgInstallerCard onShowToast={onShowToast} />
      </section>

      {/* 4-COLUMN LIVE STATUS STRIP */}
      <section className="rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] grid grid-cols-2 lg:grid-cols-4 divide-y lg:divide-y-0 lg:divide-x divide-zinc-200 dark:divide-zinc-800 font-mono tabular-nums">
        <div className="p-5">
          <div className="text-[11px] text-zinc-500 dark:text-zinc-400">Active / Semaphore</div>
          <div className="text-xl font-semibold text-zinc-950 dark:text-white mt-1">
            {state.snapshot.overview.running} / {watchdog?.max_concurrent_workers ?? 8}
          </div>
        </div>
        <div className="p-5">
          <div className="text-[11px] text-zinc-500 dark:text-zinc-400">Host RAM · Disk Free</div>
          <div className="text-xl font-semibold text-zinc-950 dark:text-white mt-1">
            {watchdog
              ? `${watchdog.ram_used_pct.toFixed(0)}% · ${watchdog.free_disk_gb.toFixed(0)} GB`
              : '54% · 325 GB'}
          </div>
        </div>
        <div className="p-5">
          <div className="text-[11px] text-zinc-500 dark:text-zinc-400">5h Sub Burst Guard</div>
          <div className="text-xl font-semibold text-zinc-950 dark:text-white mt-1">
            {watchdog
              ? `${watchdog.subscription_burst_used} / ${watchdog.subscription_burst_cap}`
              : '2 / 45'}
          </div>
        </div>
        <div className="p-5">
          <div className="text-[11px] text-zinc-500 dark:text-zinc-400">Kiro Specs · Channels</div>
          <div className="text-xl font-semibold text-zinc-950 dark:text-white mt-1">
            {specsCount} specs ·{' '}
            {(state.snapshot.gateway?.channels ?? []).filter((c) => c.enabled).length} active
          </div>
        </div>
      </section>

      {/* INTERACTIVE MENU BAR SIMULATOR + IDLE/ACTIVE NATIVE MOCKUPS */}
      <section className="space-y-6" id="menubar-preview">
        <div className="flex flex-col md:flex-row md:items-end justify-between gap-4">
          <div className="space-y-1.5">
            <div className="text-xs font-mono text-indigo-600 dark:text-indigo-400 font-medium">
              Native SwiftUI Menu Bar &amp; Dashboard Window
            </div>
            <h2 className="text-2xl sm:text-3xl font-semibold text-zinc-950 dark:text-white tracking-tight">
              macOS Menu Bar: Idle Collapse vs Active Swarm
            </h2>
            <p className="text-[13.5px] text-zinc-600 dark:text-zinc-400 max-w-xl">
              No clipped pills or noisy LaunchAgent spam. Pop out a full Dashboard window whenever
              you want to inspect sessions, keys, and live brief rankings.
            </p>
          </div>
          <div className="flex items-center gap-2 font-mono text-xs shrink-0">
            <button
              type="button"
              onClick={() => onNavigateTab('menubar')}
              className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] text-zinc-800 dark:text-zinc-200 hover:bg-zinc-50 dark:hover:bg-zinc-900 whitespace-nowrap shrink-0"
            >
              <span>Workbench</span>
              <ArrowRight className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={() => onNavigateTab('specs')}
              className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] text-zinc-800 dark:text-zinc-200 hover:bg-zinc-50 dark:hover:bg-zinc-900 whitespace-nowrap shrink-0"
            >
              <span>Specs &amp; Channels</span>
              <ArrowRight className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        <MenuBarGiga
          state={state}
          busy={busy}
          onRefresh={onRefresh}
          onRoute={onRoute}
          onRun={onRun}
          onFanout={onFanout}
          onSetIdle={onSetIdle}
          onApproveSpec={onApproveSpec}
          onRunSpec={onRunSpec}
          onToggleChannel={onToggleChannel}
          onKillWorker={onKillWorker}
          onResetKey={onResetKey}
          onAdjustProviderRpm={onAdjustProviderRpm}
          onToggleJob={onToggleJob}
          onRunJob={onRunJob}
          onHealJob={onHealJob}
          onResumeGraph={onResumeGraph}
        />

        {/* Side-by-Side Idle & Active Visual Mockups */}
        <div className="grid grid-cols-1 md:grid-cols-2 gap-6 pt-2">
          <div className="rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] overflow-hidden">
            <div className="px-5 py-3.5 border-b border-zinc-200 dark:border-zinc-800 flex items-center justify-between text-xs font-mono">
              <span className="font-semibold text-zinc-950 dark:text-white">
                01. Idle Popover &amp; Dashboard
              </span>
              <span className="text-zinc-500 dark:text-zinc-400">
                Collapsed graph · hidden host clutter
              </span>
            </div>
            {!idleFallback ? (
              <img
                src={idleMockupImg}
                alt="macOS Lingonberry Menu Bar Idle State"
                referrerPolicy="no-referrer"
                onError={() => setIdleFallback(true)}
                className="w-full h-64 object-cover"
              />
            ) : (
              <div className="h-64 flex items-center justify-center bg-zinc-900 font-mono text-xs text-zinc-400 p-4 text-center">
                Idle macOS Menu Bar Preview (collapsed graph · watchdog normal)
              </div>
            )}
          </div>

          <div className="rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] overflow-hidden">
            <div className="px-5 py-3.5 border-b border-zinc-200 dark:border-zinc-800 flex items-center justify-between text-xs font-mono">
              <span className="font-semibold text-zinc-950 dark:text-white">
                02. Active Swarm Menu Bar
              </span>
              <span className="text-emerald-600 dark:text-emerald-400">
                Live curves · PathLeases · Kill PID
              </span>
            </div>
            {!activeFallback ? (
              <img
                src={activeMockupImg}
                alt="macOS Lingonberry Menu Bar Active Swarm State"
                referrerPolicy="no-referrer"
                onError={() => setActiveFallback(true)}
                className="w-full h-64 object-cover"
              />
            ) : (
              <div className="h-64 flex items-center justify-center bg-zinc-900 font-mono text-xs text-zinc-400 p-4 text-center">
                Active macOS Menu Bar Preview (Caller → Router → Worker curves + PID kill)
              </div>
            )}
          </div>
        </div>
      </section>

      {/* ASYMMETRIC BENTO ARCHITECTURE */}
      <section className="space-y-6" id="architecture">
        <div className="flex flex-col md:flex-row md:items-end justify-between gap-4">
          <div className="space-y-1">
            <div className="text-xs font-mono text-indigo-600 dark:text-indigo-400 font-medium">
              Core Architecture
            </div>
            <h2 className="text-2xl sm:text-3xl font-semibold text-zinc-950 dark:text-white tracking-tight">
              Minimal prompt bloat &amp; verified execution
            </h2>
          </div>
          <button
            type="button"
            onClick={() => onNavigateTab('docs')}
            className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] text-xs font-mono text-zinc-700 dark:text-zinc-200 hover:bg-zinc-50 dark:hover:bg-zinc-900 whitespace-nowrap shrink-0"
          >
            <span>CLI &amp; HTTP API</span>
            <ArrowRight className="w-3.5 h-3.5" />
          </button>
        </div>

        <div className="grid grid-cols-1 lg:grid-cols-12 gap-6">
          <div className="lg:col-span-7 rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#11114] p-6 flex flex-col justify-between gap-5">
            <div className="space-y-2.5">
              <div className="text-xs font-mono text-indigo-600 dark:text-indigo-400">
                01. Selection &amp; Rerank Layer
              </div>
              <h3 className="text-lg font-semibold text-zinc-950 dark:text-white">
                Unified asset brief under 1.5 KB + optional NIM 1B reranker
              </h3>
              <p className="text-[13.5px] text-zinc-600 dark:text-zinc-400 leading-relaxed max-w-xl">
                Indexes skills, commands, hooks, loops, and agents in SQLite FTS5. Returns at most
                three high-confidence hits with past failure hints, abstains cleanly on casual chat,
                and optionally breaks close ties with{' '}
                <code className="font-mono text-xs">nvidia/nemotron-3.5-rerank-1b</code>.
              </p>
            </div>
            <div className="pt-4 border-t border-zinc-200 dark:border-zinc-800 flex flex-wrap gap-x-5 gap-y-1 text-xs font-mono text-zinc-500 dark:text-zinc-400">
              <span>5 lean MCP tools</span>
              <span>·</span>
              <span>Lazy lb_skill body read</span>
              <span>·</span>
              <span>Promptfoo + FTS5 gated</span>
            </div>
          </div>

          <div className="lg:col-span-5 rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] p-6 flex flex-col justify-between gap-5">
            <div className="space-y-2.5">
              <div className="text-xs font-mono text-zinc-500 dark:text-zinc-400">
                02. Sandbox &amp; Keychain
              </div>
              <h3 className="text-lg font-semibold text-zinc-950 dark:text-white">
                Seatbelt SBPL, Docker &amp; Bearer Proxy
              </h3>
              <p className="text-[13.5px] text-zinc-600 dark:text-zinc-400 leading-relaxed">
                Workers never touch raw API keys, <code className="font-mono text-xs">~/.ssh</code>
                , or <code className="font-mono text-xs">.env</code>. Keys stay in macOS Keychain;
                loopback API enforces <code className="font-mono text-xs">api.token</code> across
                all endpoints.
              </p>
            </div>
            <div className="pt-4 border-t border-zinc-200 dark:border-zinc-800 text-xs font-mono text-zinc-500 dark:text-zinc-400">
              proxy_token strictly scoped to /v1/*
            </div>
          </div>

          <div className="lg:col-span-12 rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] p-6 flex flex-col md:flex-row md:items-center justify-between gap-6">
            <div className="space-y-2 max-w-2xl">
              <div className="text-xs font-mono text-zinc-500 dark:text-zinc-400">
                03. Clean Uninstall &amp; Reversible Hook Wiring
              </div>
              <h3 className="text-lg font-semibold text-zinc-950 dark:text-white">
                Works standalone out of the box — reversible wiring when you want it
              </h3>
              <p className="text-[13.5px] text-zinc-600 dark:text-zinc-400 leading-relaxed">
                Wire Claude Code, Codex, or OpenCode in one click from Setup, or click Remove
                Wiring (<code className="font-mono text-xs">self-config --remove</code>) at any
                time without touching your existing agent settings.
              </p>
            </div>
            <div className="flex flex-wrap items-center gap-2.5 font-mono text-xs shrink-0">
              <button
                type="button"
                onClick={() => onNavigateTab('swarm')}
                className="px-3.5 py-2 rounded-lg border border-zinc-200 dark:border-zinc-700 hover:bg-zinc-50 dark:hover:bg-zinc-800"
              >
                Inspect Swarm
              </button>
              <button
                type="button"
                onClick={() => onNavigateTab('specs')}
                className="px-3.5 py-2 rounded-lg border border-zinc-200 dark:border-zinc-700 hover:bg-zinc-50 dark:hover:bg-zinc-800"
              >
                Inspect Kiro Specs
              </button>
            </div>
          </div>
        </div>
      </section>

      {/* CLEAN-SLATE REPLACEMENT GUIDE */}
      <section className="space-y-5" id="bootstrap">
        <div className="space-y-1">
          <div className="text-xs font-mono text-indigo-600 dark:text-indigo-400 font-medium">
            Clean-Slate Upgrade on macOS
          </div>
          <h2 className="text-2xl sm:text-3xl font-semibold text-zinc-950 dark:text-white tracking-tight">
            Replace any older local install cleanly
          </h2>
        </div>

        <div className="grid grid-cols-1 lg:grid-cols-12 gap-6">
          <div className="lg:col-span-5 rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] p-6 space-y-4">
            <div className="text-sm font-semibold text-zinc-950 dark:text-white">
              1. Remove prior local Lingonberry state
            </div>
            <div className="p-3 rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800 flex items-center justify-between gap-2 font-mono text-[11px]">
              <code className="text-zinc-700 dark:text-zinc-300 truncate">{cleanResetSnippet}</code>
              <button
                type="button"
                onClick={() => void copyText(cleanResetSnippet, 'Clean reset command copied')}
                className="text-zinc-400 hover:text-zinc-950 dark:hover:text-white shrink-0"
              >
                <Copy className="w-3.5 h-3.5" />
              </button>
            </div>

            <div className="text-sm font-semibold text-zinc-950 dark:text-white pt-1">
              2. Build standalone .app + .dmg installer
            </div>
            <div className="p-3 rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800 flex items-center justify-between gap-2 font-mono text-[11px]">
              <code className="text-zinc-700 dark:text-zinc-300 truncate">{dmgBuildSnippet}</code>
              <button
                type="button"
                onClick={() => void copyText(dmgBuildSnippet, 'DMG build command copied')}
                className="text-zinc-400 hover:text-zinc-950 dark:hover:text-white shrink-0"
              >
                <Copy className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>

          <div className="lg:col-span-7 rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] p-6 flex flex-col justify-between gap-4">
            <div className="flex items-center justify-between gap-3">
              <div className="text-sm font-semibold text-zinc-950 dark:text-white">
                Clean Verification Checklist Prompt
              </div>
              <button
                type="button"
                onClick={() =>
                  void copyText(AGENT_BOOTSTRAP_PROMPT, 'Mac verification prompt copied')
                }
                className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg bg-zinc-950 hover:bg-zinc-800 dark:bg-zinc-100 dark:hover:bg-white text-white dark:text-zinc-950 text-xs font-mono font-semibold shrink-0 transition-colors"
              >
                <Copy className="w-3.5 h-3.5" />
                <span>Copy Prompt</span>
              </button>
            </div>
            <pre className="p-3.5 rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800 font-mono text-[11px] text-zinc-700 dark:text-zinc-300 whitespace-pre-wrap leading-relaxed">
              {AGENT_BOOTSTRAP_PROMPT}
            </pre>
          </div>
        </div>
      </section>

      {/* FOCUSED MACOS DELIVERABLES TABLE */}
      <section className="space-y-5" id="matrix">
        <div className="flex flex-col md:flex-row md:items-end justify-between gap-4">
          <div className="space-y-1">
            <div className="text-xs font-mono text-indigo-600 dark:text-indigo-400 font-medium">
              Lean Repository Structure
            </div>
            <h2 className="text-2xl sm:text-3xl font-semibold text-zinc-950 dark:text-white tracking-tight">
              macOS Components &amp; Evals
            </h2>
          </div>

          <div className="flex items-center gap-1 p-1 rounded-lg bg-zinc-100 dark:bg-[#111114] border border-zinc-200 dark:border-zinc-800 self-start md:self-end">
            {(
              [
                { id: 'all', label: 'All Components' },
                { id: 'runtime', label: 'Runtime & App' },
                { id: 'quality', label: 'Benchmarks & Evals' },
              ] as const
            ).map((btn) => (
              <button
                key={btn.id}
                type="button"
                onClick={() => setMatrixFilter(btn.id)}
                className={`px-3 py-1 rounded-md text-xs font-mono transition-colors whitespace-nowrap shrink-0 ${
                  matrixFilter === btn.id
                    ? 'bg-white dark:bg-zinc-800 text-zinc-950 dark:text-white font-semibold'
                    : 'text-zinc-500 dark:text-zinc-400 hover:text-zinc-950 dark:hover:text-white'
                }`}
              >
                {btn.label}
              </button>
            ))}
          </div>
        </div>

        <div className="rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] overflow-hidden">
          <div className="overflow-x-auto">
            <table className="w-full text-left border-collapse text-xs">
              <thead>
                <tr className="bg-zinc-50 dark:bg-[#18181B]/70 border-b border-zinc-200 dark:border-zinc-800 text-zinc-500 dark:text-zinc-400 font-mono text-[11px]">
                  <th className="py-3.5 px-5 font-medium">Component</th>
                  <th className="py-3.5 px-4 font-medium">Status</th>
                  <th className="py-3.5 px-4 font-medium">Target</th>
                  <th className="py-3.5 px-4 font-medium">Directory</th>
                  <th className="py-3.5 px-4 font-medium">Command</th>
                  <th className="py-3.5 px-5 font-medium text-right">Install</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-zinc-200 dark:divide-zinc-800">
                {filteredMatrixRows.map((row) => (
                  <tr key={row.id} className="hover:bg-zinc-50 dark:hover:bg-zinc-900/40">
                    <td className="py-3.5 px-5">
                      <div className="font-semibold text-zinc-950 dark:text-white">{row.name}</div>
                      <div className="text-[11px] font-mono text-zinc-500 dark:text-zinc-400">
                        {row.subtitle}
                      </div>
                    </td>
                    <td className="py-3.5 px-4 font-mono whitespace-nowrap text-emerald-700 dark:text-emerald-400 font-semibold">
                      {row.stage}
                    </td>
                    <td className="py-3.5 px-4 font-mono text-zinc-600 dark:text-zinc-300 whitespace-nowrap">
                      {row.arch}
                    </td>
                    <td className="py-3.5 px-4 font-mono text-zinc-500 dark:text-zinc-400 whitespace-nowrap">
                      {row.targetPath}
                    </td>
                    <td className="py-3.5 px-4 font-mono">
                      <button
                        type="button"
                        onClick={() => void copyText(row.command, `Copied: ${row.command}`)}
                        className="inline-flex items-center gap-1.5 text-zinc-700 dark:text-zinc-300 hover:text-zinc-950 dark:hover:text-white text-[11px] max-w-[300px]"
                      >
                        <span className="truncate">{row.command}</span>
                        <Copy className="w-3 h-3 shrink-0 text-zinc-400" />
                      </button>
                    </td>
                    <td className="py-3.5 px-5 text-right whitespace-nowrap">
                      <button
                        type="button"
                        onClick={onOpenDownloadModal}
                        className="px-3 py-1 rounded-md border border-zinc-200 dark:border-zinc-700 text-[11px] font-mono text-zinc-700 dark:text-zinc-200 hover:bg-zinc-100 dark:hover:bg-zinc-800"
                      >
                        .dmg
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      </section>
    </div>
  );
};
