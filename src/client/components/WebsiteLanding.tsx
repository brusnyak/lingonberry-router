import React, { useCallback, useEffect, useMemo, useState } from 'react';
import {
  Archive,
  ArrowRight,
  ArrowUpRight,
  Check,
  Copy,
  Download,
  GitFork,
  RotateCcw,
  Sparkles,
  Terminal,
} from 'lucide-react';
import {
  archiveSkillsToVault,
  fetchCheckReport,
  restoreArchivedSkill,
  type RouterRuntimeState,
} from '../lib/routerClient';
import type { CheckReport } from '../../types';
import { MacDmgInstallerCard } from './MacDmgInstallerCard';
import { MenuBarGiga } from './MenuBarGiga';
import idleMockupImg from '../../assets/images/menubar_idle_preview_1795822249074.jpg';
import activeMockupImg from '../../assets/images/menubar_active_preview_1795822249329.jpg';

type HeroPlaygroundMode = 'unbloat' | 'brief' | 'abstain';
type TargetAgent = 'Claude Code' | 'Codex' | 'OpenCode' | 'Any CLI';
type HandoffPreset = 'preflight' | 'unbloat' | 'bootstrap';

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

const QUICK_CHECK_CMD = 'lingonberry check . "fix auth middleware"';

const STEP1_SAFE_BUILD =
  'cd core && cargo test --locked && cargo build --release --locked && cd ../ui/macos-swift && swift test && swift build -c release && cd .. && ./scripts/build_mac_app.sh --dmg && bash evals/run_promptfoo.sh';

const STEP2_CLEAN_WIPE =
  'pkill -f lingonberry-core || true; pkill -f lingonberry-tray || true; lingonberry-core self-config --remove 2>/dev/null || true; rm -rf ~/.lingonberry ~/.cargo/bin/lingonberry-core /usr/local/bin/lingonberry-core /usr/local/bin/lingonberry "/Applications/Lingonberry Router.app"; open dist/Lingonberry-Router.dmg';

function buildHandoffArtifacts(agent: TargetAgent, preset: HandoffPreset) {
  const agentFlag =
    agent === 'Claude Code'
      ? 'Claude Code'
      : agent === 'Codex'
        ? 'Codex CLI'
        : agent === 'OpenCode'
          ? 'OpenCode'
          : 'your coding agent';

  if (preset === 'unbloat') {
    const command = 'lingonberry check . --stale-days 30 --json';
    const prompt = `Before editing anything in this repo (${agentFlag}):
1. Run \`${command}\` to audit always-loaded files (AGENTS.md / CLAUDE.md) plus installed skills/commands/hooks.
2. Review any \`stale_unused\`, \`duplicate_trigger\`, or \`oversized\` findings and check last-used timestamps for reliability.
3. Propose the exact \`lingonberry check --apply --archive <names>\` command for my approval so stale skills move cleanly to ~/.lingonberry/archive/skills/ (100% restorable via \`--restore\`) instead of bloating every turn.`;
    return { command, prompt };
  }

  if (preset === 'bootstrap') {
    const command = 'brew install --cask --no-quarantine ./packaging/LingonberryBar.rb && lingonberry check .';
    const prompt = `Bootstrap Lingonberry Router cleanly on this Mac for ${agentFlag}:
1. Install without Apple Developer ID quarantine prompts using \`brew install --cask --no-quarantine ./packaging/LingonberryBar.rb\` (or open dist/Lingonberry-Router.dmg, drag to Applications, and run \`xattr -dr com.apple.quarantine "/Applications/Lingonberry Router.app"\`).
2. Launch "/Applications/Lingonberry Router.app" so it creates ~/.lingonberry, api.token (0600), and 127.0.0.1:8799.
3. Run \`lingonberry check . "<task>"\` so unused skills are archived to cold storage and only the top-3 matched skills (<1.5 KB) stay in context.`;
    return { command, prompt };
  }

  const command = 'lingonberry check . "<your task>"';
  const prompt = `Run this pre-flight check before starting work in ${agentFlag}:
1. Execute \`lingonberry check . "<task>" --json\` first.
2. Use only the returned <1.5 KB top-3 brief (or lazy-load a matched skill via \`lb_skill\` / \`lingonberry brief\`). If nothing matches, keep context empty.
3. If \`findings\` flags unused, duplicate, or oversized skills/prompts, list the suggested archive targets and ask me before running \`lingonberry check --apply --archive <names>\`.`;
  return { command, prompt };
}

function previewCompactBrief(prompt: string, mode: HeroPlaygroundMode) {
  const lower = prompt.trim().toLowerCase();
  const trivialChat =
    mode === 'abstain' ||
    lower.length < 18 ||
    /^(hi|hello|thanks|ok|what time|convert |what is \d+|who won|why is the sky|tell me a joke)/.test(
      lower
    );

  if (trivialChat) {
    return {
      abstained: true,
      assetName: 'none (abstained cleanly)',
      assetKind: 'abstain',
      bytes: 0,
      baselineBytes: 14200,
      gate: 'none',
      worker: 'bypassed (0 extra tokens)',
      vaultNote: '0 B injected on casual chat',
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
    bytes: mode === 'unbloat' ? 612 : 418,
    baselineBytes: 14200,
    gate,
    worker,
    vaultNote: mode === 'unbloat' ? '2 stale skills -> cold vault' : 'lazy lb_skill on demand',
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
  const [heroMode, setHeroMode] = useState<HeroPlaygroundMode>('unbloat');
  const [brainPrompt, setBrainPrompt] = useState(
    'Refactor auth token middleware in core/src/server.rs and run cargo test'
  );
  const [emblemFallback, setEmblemFallback] = useState(false);
  const [idleFallback, setIdleFallback] = useState(false);
  const [activeFallback, setActiveFallback] = useState(false);

  // Handoff state
  const [selectedAgent, setSelectedAgent] = useState<TargetAgent>('Claude Code');
  const [handoffPreset, setHandoffPreset] = useState<HandoffPreset>('preflight');
  const [copiedId, setCopiedId] = useState<string | null>(null);

  // Interactive Cold Vault Check simulator state
  const [checkReport, setCheckReport] = useState<CheckReport | null>(null);
  const [checkBusy, setCheckBusy] = useState(false);

  const loadSimulatorCheck = useCallback(async () => {
    try {
      const report = await fetchCheckReport('.', brainPrompt.trim() || undefined, 30);
      setCheckReport(report);
    } catch {
      // Initial static-sandbox or daemon check fallback
    }
  }, [brainPrompt]);

  useEffect(() => {
    void loadSimulatorCheck();
  }, [loadSimulatorCheck]);

  const copyText = async (key: string, text: string, label: string) => {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      // Clipboard fallback still surfaces confirmation toast.
    }
    setCopiedId(key);
    onShowToast(label);
    setTimeout(() => {
      setCopiedId((prev) => (prev === key ? null : prev));
    }, 1800);
  };

  const handleArchiveSingle = async (name: string) => {
    setCheckBusy(true);
    try {
      const res = await archiveSkillsToVault([name], '.');
      setCheckReport(res.report);
      onShowToast(`Archived ${name} to cold vault`);
    } catch (err) {
      onShowToast(err instanceof Error ? err.message : 'Archive failed');
    } finally {
      setCheckBusy(false);
    }
  };

  const handleArchiveAllFindings = async () => {
    if (!checkReport) return;
    const targets = checkReport.findings
      .filter((f) => f.kind !== 'bloated_config')
      .map((f) => f.name);
    if (targets.length === 0) return;
    setCheckBusy(true);
    try {
      const res = await archiveSkillsToVault(targets, '.');
      setCheckReport(res.report);
      onShowToast(`Archived ${res.archived.length} skill(s) to cold vault`);
    } catch (err) {
      onShowToast(err instanceof Error ? err.message : 'Archive failed');
    } finally {
      setCheckBusy(false);
    }
  };

  const handleRestoreSingle = async (name: string) => {
    setCheckBusy(true);
    try {
      const res = await restoreArchivedSkill(name, '.');
      setCheckReport(res.report);
      onShowToast(`Restored ${name} from cold vault`);
    } catch (err) {
      onShowToast(err instanceof Error ? err.message : 'Restore failed');
    } finally {
      setCheckBusy(false);
    }
  };

  const briefPreview = useMemo(
    () => previewCompactBrief(brainPrompt, heroMode),
    [brainPrompt, heroMode]
  );

  const ratioScale = useMemo(() => {
    if (briefPreview.abstained) return 0.02;
    return Math.min(1, Math.max(0.04, briefPreview.bytes / briefPreview.baselineBytes));
  }, [briefPreview]);

  const handoff = useMemo(
    () => buildHandoffArtifacts(selectedAgent, handoffPreset),
    [selectedAgent, handoffPreset]
  );

  const archivableFindings = useMemo(
    () => (checkReport?.findings ?? []).filter((f) => f.kind !== 'bloated_config'),
    [checkReport]
  );

  return (
    <div className="flex flex-col gap-20 pb-16">
      {/* 1. HERO: PRE-FLIGHT CONTEXT AUDIT + COMPACT BRIEF */}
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
                  macOS 14+ · Rust Core + SwiftUI · Unsigned DMG + Brew
                </span>
                <div className="text-zinc-400 dark:text-zinc-500 mt-0.5">
                  Pre-Flight Context Check · Cold Skill Vault · &lt;1.5 KB Brief
                </div>
              </div>
            </div>

            <h1 className="text-3xl sm:text-[42px] font-semibold tracking-tight text-zinc-950 dark:text-white leading-[1.12] [text-wrap:balance]">
              Audit agent bloat. Route every task under 1.5 KB.
            </h1>

            <p className="text-[15px] text-zinc-600 dark:text-zinc-400 leading-relaxed max-w-lg">
              Before an agent writes a line of code, run{' '}
              <code className="font-mono text-xs">lingonberry check .</code> to catch unused,
              duplicate, and oversized skills, move stale prompts into a reversible cold vault, and
              surface only the top-3 verified matches.
            </p>

            {/* Primary Pre-Flight 1-Liner */}
            <div className="rounded-lg p-1.5 flex items-center justify-between gap-2 bg-white dark:bg-[#111114] border border-zinc-200 dark:border-zinc-800">
              <div className="flex items-center gap-2 pl-3 font-mono text-xs text-zinc-700 dark:text-zinc-200 truncate">
                <span className="text-indigo-600 dark:text-indigo-400 select-none font-semibold">
                  $
                </span>
                <span className="truncate">{QUICK_CHECK_CMD}</span>
              </div>
              <button
                type="button"
                onClick={() => void copyText('hero-check', QUICK_CHECK_CMD, 'Pre-flight check copied')}
                className="flex items-center gap-1.5 px-3 py-1.5 rounded-md bg-zinc-100 hover:bg-zinc-200 dark:bg-zinc-800 dark:hover:bg-zinc-700 text-zinc-800 dark:text-white text-[11px] font-mono transition-colors shrink-0"
              >
                {copiedId === 'hero-check' ? (
                  <Check className="w-3 h-3 text-emerald-600 dark:text-emerald-400" />
                ) : (
                  <Copy className="w-3 h-3" />
                )}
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

              <a
                href="#agent-handoff"
                className="inline-flex items-center gap-2 px-4 py-2.5 rounded-lg bg-white dark:bg-[#111114] border border-zinc-200 dark:border-zinc-800 text-zinc-900 dark:text-white text-[13px] font-medium hover:bg-zinc-50 dark:hover:bg-zinc-900 transition-colors whitespace-nowrap shrink-0"
              >
                <Terminal className="w-4 h-4 text-indigo-600 dark:text-indigo-400" />
                <span>Hand to Agent</span>
              </a>

              <button
                type="button"
                onClick={onOpenTelemetryModal}
                className="inline-flex items-center gap-1 px-2 py-2 text-zinc-500 dark:text-zinc-400 hover:text-zinc-950 dark:hover:text-white text-xs font-mono whitespace-nowrap shrink-0"
              >
                <span>Inspector (⌘K)</span>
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
            <span>Reversible Cold Vault</span>
          </div>
        </div>

        {/* Right Column: Motion-Interactive Pre-Flight & Brief Reduction Card */}
        <div className="lg:col-span-6 relative rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] p-6 flex flex-col justify-between gap-5 shadow-xs">
          <div className="space-y-4">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-1 p-0.5 rounded-lg bg-zinc-100 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800 font-mono text-[11px]">
                {(
                  [
                    { id: 'unbloat', label: 'Unbloat Check' },
                    { id: 'brief', label: '<1.5 KB Brief' },
                    { id: 'abstain', label: 'Abstain Check' },
                  ] as const
                ).map((m) => (
                  <button
                    key={m.id}
                    type="button"
                    onClick={() => {
                      setHeroMode(m.id);
                      if (m.id === 'abstain') {
                        setBrainPrompt('what time is it in Tokyo right now?');
                      } else if (brainPrompt.startsWith('what time is it')) {
                        setBrainPrompt(
                          'Refactor auth token middleware in core/src/server.rs and run cargo test'
                        );
                      }
                    }}
                    className={`px-2.5 py-1 rounded-md transition-colors whitespace-nowrap shrink-0 ${
                      heroMode === m.id
                        ? 'bg-white dark:bg-zinc-800 text-zinc-950 dark:text-white font-semibold'
                        : 'text-zinc-600 dark:text-zinc-400 hover:text-zinc-950 dark:hover:text-white'
                    }`}
                  >
                    {m.label}
                  </button>
                ))}
              </div>

              <span className="text-[11px] font-mono text-zinc-500 dark:text-zinc-400 tabular-nums">
                {briefPreview.bytes} B vs 14.2 KB raw
              </span>
            </div>

            {/* Animated Compositor Context Budget Bar */}
            <div className="p-3 rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800 space-y-2">
              <div className="flex items-center justify-between text-[11px] font-mono">
                <span className="text-zinc-500 dark:text-zinc-400">
                  Injected Prompt Payload
                </span>
                <span className="text-emerald-700 dark:text-emerald-400 font-semibold tabular-nums">
                  {briefPreview.abstained
                    ? '100% pruned (0 B injected)'
                    : `${Math.round((1 - ratioScale) * 100)}% trimmed`}
                </span>
              </div>
              <div className="h-2 rounded-full bg-zinc-200 dark:bg-zinc-800 overflow-hidden">
                <div
                  className={`h-full rounded-full origin-left transition-transform duration-300 ease-out motion-reduce:transition-none ${
                    briefPreview.abstained ? 'bg-emerald-500' : 'bg-indigo-600 dark:bg-indigo-400'
                  }`}
                  style={{ transform: `scaleX(${ratioScale})` }}
                />
              </div>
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
                <dt className="text-[10.5px] text-zinc-400">3. Cold Vault / Load</dt>
                <dd className="text-zinc-800 dark:text-zinc-200 mt-0.5 truncate">
                  {briefPreview.vaultNote}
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
                onClick={() => {
                  setHeroMode('abstain');
                  setBrainPrompt('what time is it in Tokyo right now?');
                }}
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
              <span>Setup &amp; Check</span>
              <ArrowRight className="w-3 h-3" />
            </button>
          </div>
        </div>
      </section>

      {/* 2. AGENT PRE-FLIGHT HANDOFF & INTERACTIVE COLD VAULT UNBLOAT SIMULATOR */}
      <section className="space-y-6" id="agent-handoff">
        <div className="flex flex-col md:flex-row md:items-end justify-between gap-4">
          <div className="space-y-1">
            <div className="text-xs font-mono text-indigo-600 dark:text-indigo-400 font-medium">
              Pre-Flight Check &amp; Cold Vault
            </div>
            <h2 className="text-2xl sm:text-3xl font-semibold text-zinc-950 dark:text-white tracking-tight">
              Hand your agent one clean check before it starts
            </h2>
          </div>
          <span className="text-xs font-mono text-zinc-500 dark:text-zinc-400">
            Zero-destructive cleanup · Restore archived skills anytime
          </span>
        </div>

        <div className="grid grid-cols-1 lg:grid-cols-12 gap-6 items-stretch">
          {/* Left: Ready-to-Hand Agent Prompt & Command Generator */}
          <div className="lg:col-span-6 rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] p-6 flex flex-col justify-between gap-5">
            <div className="space-y-4">
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-2 text-sm font-semibold text-zinc-950 dark:text-white">
                  <Sparkles className="w-4 h-4 text-indigo-600 dark:text-indigo-400" />
                  <span>Agent Handoff Prompt Builder</span>
                </div>
                <span className="text-[11px] font-mono text-zinc-400">Copy &amp; paste</span>
              </div>

              <div className="space-y-2">
                <div className="text-[11px] font-mono text-zinc-500 dark:text-zinc-400">
                  1. Target coding agent
                </div>
                <div className="flex flex-wrap gap-1.5">
                  {(['Claude Code', 'Codex', 'OpenCode', 'Any CLI'] as const).map((agent) => (
                    <button
                      key={agent}
                      type="button"
                      onClick={() => setSelectedAgent(agent)}
                      className={`px-3 py-1.5 rounded-lg text-xs font-mono border transition-colors whitespace-nowrap shrink-0 ${
                        selectedAgent === agent
                          ? 'bg-zinc-950 dark:bg-zinc-100 text-white dark:text-zinc-950 border-zinc-950 dark:border-zinc-100 font-semibold'
                          : 'bg-zinc-50 dark:bg-[#09090B] text-zinc-600 dark:text-zinc-400 border-zinc-200 dark:border-zinc-800 hover:text-zinc-950 dark:hover:text-white'
                      }`}
                    >
                      {agent}
                    </button>
                  ))}
                </div>
              </div>

              <div className="space-y-2">
                <div className="text-[11px] font-mono text-zinc-500 dark:text-zinc-400">
                  2. Pre-flight goal
                </div>
                <div className="flex flex-wrap gap-1.5">
                  {(
                    [
                      { id: 'preflight', label: 'Pre-Flight Check + Brief' },
                      { id: 'unbloat', label: 'Archive Unused Skills' },
                      { id: 'bootstrap', label: 'Fresh Mac Bootstrap' },
                    ] as const
                  ).map((p) => (
                    <button
                      key={p.id}
                      type="button"
                      onClick={() => setHandoffPreset(p.id)}
                      className={`px-3 py-1.5 rounded-lg text-xs font-mono border transition-colors whitespace-nowrap shrink-0 ${
                        handoffPreset === p.id
                          ? 'border-indigo-500 bg-indigo-50/70 dark:bg-indigo-950/30 text-indigo-700 dark:text-indigo-300 font-semibold'
                          : 'bg-zinc-50 dark:bg-[#09090B] text-zinc-600 dark:text-zinc-400 border-zinc-200 dark:border-zinc-800 hover:text-zinc-950 dark:hover:text-white'
                      }`}
                    >
                      {p.label}
                    </button>
                  ))}
                </div>
              </div>

              <div className="p-3 rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800 flex items-center justify-between gap-2 font-mono text-[11px]">
                <code className="text-zinc-800 dark:text-zinc-200 truncate">{handoff.command}</code>
                <button
                  type="button"
                  onClick={() =>
                    void copyText('handoff-cmd', handoff.command, 'Agent command copied')
                  }
                  className="inline-flex items-center gap-1 px-2.5 py-1 rounded bg-white dark:bg-zinc-800 border border-zinc-200 dark:border-zinc-700 text-zinc-700 dark:text-zinc-200 shrink-0"
                >
                  {copiedId === 'handoff-cmd' ? <Check className="w-3 h-3" /> : <Copy className="w-3 h-3" />}
                  <span>Copy Cmd</span>
                </button>
              </div>

              <pre className="p-3.5 rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800 font-mono text-[11px] text-zinc-700 dark:text-zinc-300 whitespace-pre-wrap leading-relaxed">
                {handoff.prompt}
              </pre>
            </div>

            <div className="flex items-center justify-between gap-3 pt-3 border-t border-zinc-200 dark:border-zinc-800">
              <span className="text-[11px] font-mono text-zinc-500 dark:text-zinc-400">
                Works via CLI, HTTP, or 5-tool MCP
              </span>
              <button
                type="button"
                onClick={() =>
                  void copyText('handoff-prompt', handoff.prompt, `Copied ${selectedAgent} prompt`)
                }
                className="inline-flex items-center gap-1.5 px-4 py-2 rounded-lg bg-zinc-950 hover:bg-zinc-800 dark:bg-zinc-100 dark:hover:bg-white text-white dark:text-zinc-950 text-xs font-mono font-semibold transition-colors shrink-0"
              >
                {copiedId === 'handoff-prompt' ? (
                  <Check className="w-3.5 h-3.5" />
                ) : (
                  <Copy className="w-3.5 h-3.5" />
                )}
                <span>Copy Prompt for {selectedAgent}</span>
              </button>
            </div>
          </div>

          {/* Right: Interactive Cold Vault Unbloat Simulator */}
          <div className="lg:col-span-6 rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] p-6 flex flex-col justify-between gap-5">
            <div className="space-y-4">
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-2 text-sm font-semibold text-zinc-950 dark:text-white">
                  <Archive className="w-4 h-4 text-indigo-600 dark:text-indigo-400" />
                  <span>Interactive Cold-Vault Unbloat</span>
                </div>
                <button
                  type="button"
                  disabled={checkBusy || archivableFindings.length === 0}
                  onClick={() => void handleArchiveAllFindings()}
                  className="px-3 py-1 rounded-md bg-zinc-950 hover:bg-zinc-800 dark:bg-zinc-100 dark:hover:bg-white text-white dark:text-zinc-950 text-[11px] font-mono font-semibold disabled:opacity-40 transition-colors"
                >
                  {archivableFindings.length > 0
                    ? `Archive ${archivableFindings.length} Flagged`
                    : 'All Clean'}
                </button>
              </div>

              {/* Compact Summary Strip */}
              <div className="grid grid-cols-3 gap-2.5 font-mono text-xs tabular-nums">
                <div className="p-3 rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800">
                  <div className="text-[10.5px] text-zinc-400">Always-Loaded</div>
                  <div className="font-semibold text-zinc-950 dark:text-white mt-0.5">
                    {checkReport ? `~${checkReport.summary.always_loaded_tokens} tok` : '~1,450 tok'}
                  </div>
                </div>
                <div className="p-3 rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800">
                  <div className="text-[10.5px] text-zinc-400">Reclaimable</div>
                  <div className="font-semibold text-indigo-600 dark:text-indigo-400 mt-0.5">
                    {checkReport ? `~${checkReport.summary.reclaimable_tokens} tok` : '0 tok'}
                  </div>
                </div>
                <div className="p-3 rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800">
                  <div className="text-[10.5px] text-zinc-400">Cold Archive</div>
                  <div className="font-semibold text-emerald-700 dark:text-emerald-400 mt-0.5">
                    {checkReport?.summary.cold_archive_count ?? 0} stored
                  </div>
                </div>
              </div>

              {/* Active Bloat / Stale Findings */}
              <div className="space-y-2">
                <div className="text-[11px] font-mono text-zinc-500 dark:text-zinc-400">
                  Detected Unbloat Candidates ({checkReport?.findings.length ?? 0})
                </div>
                <div className="rounded-lg border border-zinc-200 dark:border-zinc-800 divide-y divide-zinc-200 dark:divide-zinc-800 max-h-48 overflow-y-auto">
                  {!checkReport || checkReport.findings.length === 0 ? (
                    <div className="p-4 text-xs font-mono text-emerald-700 dark:text-emerald-400">
                      Workspace context is lean — zero unused or duplicate skills left in hot path.
                    </div>
                  ) : (
                    checkReport.findings.map((finding) => {
                      const isConfig = finding.kind === 'bloated_config';
                      return (
                        <div
                          key={`${finding.kind}-${finding.name}`}
                          className="p-3 flex items-center justify-between gap-3 text-xs transition-opacity duration-200"
                        >
                          <div className="min-w-0 space-y-0.5">
                            <div className="font-mono font-semibold text-zinc-950 dark:text-white truncate">
                              {finding.name}{' '}
                              <span className="font-normal text-zinc-400">
                                · {finding.kind} · ~{finding.est_tokens} tok
                              </span>
                            </div>
                            <div className="text-[11px] text-zinc-500 dark:text-zinc-400 truncate">
                              {finding.reason}
                            </div>
                          </div>
                          {isConfig ? (
                            <span className="text-[11px] font-mono text-zinc-400 shrink-0">
                              Manual split
                            </span>
                          ) : (
                            <button
                              type="button"
                              disabled={checkBusy}
                              onClick={() => void handleArchiveSingle(finding.name)}
                              className="px-2.5 py-1 rounded-md border border-zinc-200 dark:border-zinc-700 bg-zinc-50 dark:bg-[#09090B] hover:bg-zinc-100 dark:hover:bg-zinc-800 text-[11px] font-mono shrink-0 transition-colors"
                            >
                              Archive
                            </button>
                          )}
                        </div>
                      );
                    })
                  )}
                </div>
              </div>

              {/* Cold Archive Vault (Reversible Restore) */}
              <div className="space-y-2">
                <div className="text-[11px] font-mono text-zinc-500 dark:text-zinc-400">
                  Cold Archive Vault (~/.lingonberry/archive/skills/)
                </div>
                <div className="rounded-lg border border-zinc-200 dark:border-zinc-800 divide-y divide-zinc-200 dark:divide-zinc-800 max-h-32 overflow-y-auto bg-zinc-50 dark:bg-[#09090B]">
                  {(checkReport?.archived ?? []).length === 0 ? (
                    <div className="p-3 text-[11px] font-mono text-zinc-400">
                      Click Archive above to test moving a stale skill to cold storage.
                    </div>
                  ) : (
                    checkReport!.archived.map((item) => (
                      <div
                        key={item.id}
                        className="p-2.5 flex items-center justify-between gap-2 text-xs font-mono"
                      >
                        <div className="truncate text-zinc-700 dark:text-zinc-300">
                          <span className="font-semibold text-zinc-950 dark:text-white">
                            {item.name}
                          </span>{' '}
                          <span className="text-zinc-400">· ~{item.est_tokens} tok · indexed</span>
                        </div>
                        <button
                          type="button"
                          disabled={checkBusy}
                          onClick={() => void handleRestoreSingle(item.name)}
                          className="inline-flex items-center gap-1 px-2 py-1 rounded border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-zinc-800 hover:bg-zinc-100 dark:hover:bg-zinc-700 text-[11px] shrink-0"
                        >
                          <RotateCcw className="w-3 h-3" />
                          <span>Restore</span>
                        </button>
                      </div>
                    ))
                  )}
                </div>
              </div>
            </div>
          </div>
        </div>
      </section>

      {/* 3. STYLED MACOS DMG INSTALLER & SAFE CLEAN-SLATE REPLACEMENT */}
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
            Zero PATH exports · Ad-hoc signed + --no-quarantine · Auto-inits ~/.lingonberry
          </span>
        </div>

        <MacDmgInstallerCard onShowToast={onShowToast} />

        {/* Safe 2-Step Clean-Slate Upgrade Order */}
        <div className="rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] p-5 grid grid-cols-1 lg:grid-cols-2 gap-4">
          <div className="space-y-2">
            <div className="text-xs font-semibold text-zinc-950 dark:text-white">
              Step 1 · Build &amp; test new .dmg first (non-destructive)
            </div>
            <div className="p-2.5 rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800 flex items-center justify-between gap-2 font-mono text-[11px]">
              <code className="text-zinc-700 dark:text-zinc-300 truncate">{STEP1_SAFE_BUILD}</code>
              <button
                type="button"
                onClick={() => void copyText('step1', STEP1_SAFE_BUILD, 'Step 1 build command copied')}
                className="inline-flex items-center gap-1 px-2 py-1 rounded bg-white dark:bg-zinc-800 border border-zinc-200 dark:border-zinc-700 shrink-0"
              >
                {copiedId === 'step1' ? <Check className="w-3 h-3" /> : <Copy className="w-3 h-3" />}
                <span>Copy</span>
              </button>
            </div>
          </div>

          <div className="space-y-2">
            <div className="text-xs font-semibold text-zinc-950 dark:text-white">
              Step 2 · Green-light wipe old local ~/.lingonberry &amp; open .dmg
            </div>
            <div className="p-2.5 rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800 flex items-center justify-between gap-2 font-mono text-[11px]">
              <code className="text-zinc-700 dark:text-zinc-300 truncate">{STEP2_CLEAN_WIPE}</code>
              <button
                type="button"
                onClick={() => void copyText('step2', STEP2_CLEAN_WIPE, 'Step 2 clean wipe copied')}
                className="inline-flex items-center gap-1 px-2 py-1 rounded bg-white dark:bg-zinc-800 border border-zinc-200 dark:border-zinc-700 shrink-0"
              >
                {copiedId === 'step2' ? <Check className="w-3 h-3" /> : <Copy className="w-3 h-3" />}
                <span>Copy</span>
              </button>
            </div>
          </div>
        </div>
      </section>

      {/* 4. NATIVE SWIFTUI MENU BAR PREVIEW */}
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
              Inspect running Seatbelt worktrees, key pool rotation, and live cold-vault hygiene right
              from the macOS menu bar or full Dashboard window.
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
              onClick={() => onNavigateTab('swarm')}
              className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] text-zinc-800 dark:text-zinc-200 hover:bg-zinc-50 dark:hover:bg-zinc-900 whitespace-nowrap shrink-0"
            >
              <span>Swarm &amp; DAG</span>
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
                Collapsed graph · quiet menu bar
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
    </div>
  );
};
