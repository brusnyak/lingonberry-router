import React, { useCallback, useEffect, useMemo, useState } from 'react';
import {
  Archive,
  Check,
  FolderLock,
  Layers,
  Play,
  RefreshCw,
  RotateCcw,
  Search,
  Sparkles,
  Trash2,
  Wrench,
} from 'lucide-react';
import {
  archiveSkillsToVault,
  fetchCheckReport,
  fetchDoctor,
  fetchPrompts,
  getDefaultSkillVaults,
  readSkill,
  reindexSkills,
  renderPrompt,
  restoreArchivedSkill,
  runHygieneSweep,
  searchSkills,
  updateSkillVaults,
  type RouterRuntimeState,
} from '../lib/routerClient';
import type {
  CheckReport,
  DoctorReport,
  HygieneReport,
  PromptTemplate,
  RenderedPrompt,
  SkillDocument,
  SkillIndexEntry,
} from '../../types';

interface SetupLibraryPageProps {
  state: RouterRuntimeState;
  busy: boolean;
  onShowToast: (msg: string) => void;
  onNavigateDocs: () => void;
  onApplySelfConfig: (targets: string[]) => Promise<void> | void;
  onTrustWorkspace: (path: string, profiles: string[]) => Promise<void> | void;
  onRevokeWorkspace: (path: string) => Promise<void> | void;
  onRoutePrompt: (params: { prompt: string; caller: string; worktree: boolean }) => Promise<void> | void;
  onFanoutPrompt: (params: { prompt: string; caller: string; worktree: boolean }) => Promise<void> | void;
  onRescan: () => Promise<void> | void;
}

const PROMPT_CATEGORIES = [
  'all',
  'audit',
  'architecture',
  'debug',
  'security',
  'ops',
  'skills',
  'orchestration',
] as const;

export const SetupLibraryPage: React.FC<SetupLibraryPageProps> = ({
  state,
  busy,
  onShowToast,
  onNavigateDocs,
  onApplySelfConfig,
  onTrustWorkspace,
  onRevokeWorkspace,
  onRoutePrompt,
  onFanoutPrompt,
  onRescan,
}) => {
  const snap = state.snapshot;
  const readiness = snap.readiness;
  const trustedWorkspaces = snap.trusted_workspaces ?? [];

  // Doctor, Context Bloat Check & Hygiene state
  const [doctor, setDoctor] = useState<DoctorReport | null>(null);
  const [doctorCwd, setDoctorCwd] = useState('~/Code/my-project');
  const [doctorLoading, setDoctorLoading] = useState(false);
  const [checkReport, setCheckReport] = useState<CheckReport | null>(null);
  const [checkBusy, setCheckBusy] = useState(false);
  const [hygieneReport, setHygieneReport] = useState<HygieneReport | null>(null);
  const [hygieneBusy, setHygieneBusy] = useState(false);

  // Trusted workspaces form state
  const [wsPath, setWsPath] = useState('');
  const [wsProfiles, setWsProfiles] = useState('staging,dev');

  // Cold Skill Vaults & Lazy FTS5 Explorer
  const [vaultsText, setVaultsText] = useState(() => getDefaultSkillVaults().join(', '));
  const [skillQuery, setSkillQuery] = useState('');
  const [skillHits, setSkillHits] = useState<SkillIndexEntry[]>([]);
  const [totalIndexed, setTotalIndexed] = useState<number>(snap.indexed_skills_count ?? 0);
  const [skillsLoading, setSkillsLoading] = useState(false);
  const [selectedSkillDoc, setSelectedSkillDoc] = useState<SkillDocument | null>(null);
  const [skillDocLoading, setSkillDocLoading] = useState(false);

  // Prompt Library Workbench
  const [promptCategory, setPromptCategory] = useState<string>('all');
  const [promptSearch, setPromptSearch] = useState('');
  const [prompts, setPrompts] = useState<PromptTemplate[]>([]);
  const [promptsLoading, setPromptsLoading] = useState(false);
  const [selectedPromptId, setSelectedPromptId] = useState<string>('parallel-fanout-audit');
  const [promptVars, setPromptVars] = useState<Record<string, string>>({
    target: 'core/src/server.rs',
    focus: 'auth & concurrency',
  });
  const [rendered, setRendered] = useState<RenderedPrompt | null>(null);

  const runDoctorCheck = useCallback(
    async (cwd?: string) => {
      setDoctorLoading(true);
      try {
        const res = await fetchDoctor(cwd?.trim() || undefined, false);
        setDoctor(res);
      } catch (err) {
        onShowToast(err instanceof Error ? err.message : 'Doctor check failed');
      } finally {
        setDoctorLoading(false);
      }
    },
    [onShowToast]
  );

  const runSkillQuery = useCallback(async (q: string) => {
    setSkillsLoading(true);
    try {
      const res = await searchSkills(q, 15);
      setSkillHits(res.results);
      setTotalIndexed(res.total_indexed);
    } finally {
      setSkillsLoading(false);
    }
  }, []);

  const refreshPromptsList = useCallback(async (category: string, q: string) => {
    setPromptsLoading(true);
    try {
      const list = await fetchPrompts(category === 'all' ? undefined : category, q || undefined);
      setPrompts(list);
    } finally {
      setPromptsLoading(false);
    }
  }, []);

  const runContextCheck = useCallback(async (cwd?: string) => {
    setCheckBusy(true);
    try {
      const report = await fetchCheckReport(cwd?.trim() || '.', undefined, 30);
      setCheckReport(report);
    } catch (err) {
      onShowToast(err instanceof Error ? err.message : 'Context check failed');
    } finally {
      setCheckBusy(false);
    }
  }, [onShowToast]);

  useEffect(() => {
    void runDoctorCheck(doctorCwd);
    void runContextCheck(doctorCwd);
    void runSkillQuery('');
  }, [runDoctorCheck, runContextCheck, runSkillQuery, doctorCwd]);

  useEffect(() => {
    void refreshPromptsList(promptCategory, promptSearch);
  }, [promptCategory, promptSearch, refreshPromptsList]);

  const selectedTemplate = useMemo(
    () => prompts.find((p) => p.id === selectedPromptId) ?? prompts[0] ?? null,
    [prompts, selectedPromptId]
  );

  useEffect(() => {
    if (!selectedTemplate) {
      setRendered(null);
      return;
    }
    let cancelled = false;
    void renderPrompt(selectedTemplate.id, promptVars).then((res) => {
      if (!cancelled) setRendered(res);
    });
    return () => {
      cancelled = true;
    };
  }, [selectedTemplate, promptVars]);

  const handleOpenSkill = async (id: string) => {
    setSkillDocLoading(true);
    try {
      const doc = await readSkill(id);
      setSelectedSkillDoc(doc);
    } catch (err) {
      onShowToast(err instanceof Error ? err.message : 'Failed to load skill body');
    } finally {
      setSkillDocLoading(false);
    }
  };

  const handleSaveVaults = async () => {
    const list = vaultsText
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean);
    try {
      await updateSkillVaults(list);
      await reindexSkills();
      await runSkillQuery(skillQuery);
      onShowToast(`Indexed ${list.length} cold skill vault path(s)`);
    } catch (err) {
      onShowToast(err instanceof Error ? err.message : 'Vault reindex failed');
    }
  };

  const handleTrustSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!wsPath.trim()) return;
    const profiles = wsProfiles
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean);
    await onTrustWorkspace(wsPath.trim(), profiles);
    setWsPath('');
    onShowToast('Workspace SHA-256 trust saved');
    void runDoctorCheck(doctorCwd);
  };

  const handleHygiene = async (vacuum: boolean) => {
    setHygieneBusy(true);
    try {
      const res = await runHygieneSweep(vacuum);
      setHygieneReport(res);
      onShowToast(`Hygiene swept ${res.pruned_runs} runs & ${res.pruned_worktrees} worktrees`);
    } catch (err) {
      onShowToast(err instanceof Error ? err.message : 'Hygiene run failed');
    } finally {
      setHygieneBusy(false);
    }
  };

  const handleArchiveSkills = async (names: string[]) => {
    if (names.length === 0) return;
    setCheckBusy(true);
    try {
      const res = await archiveSkillsToVault(names, doctorCwd || '.');
      setCheckReport(res.report);
      onShowToast(`Archived ${res.archived.length} skill(s) to ~/.lingonberry/archive/skills/`);
    } catch (err) {
      onShowToast(err instanceof Error ? err.message : 'Archive failed');
    } finally {
      setCheckBusy(false);
    }
  };

  const handleRestoreArchived = async (name: string) => {
    setCheckBusy(true);
    try {
      const res = await restoreArchivedSkill(name, doctorCwd || '.');
      setCheckReport(res.report);
      onShowToast(`Restored ${res.restored.name} back to ${res.restored.original_path}`);
    } catch (err) {
      onShowToast(err instanceof Error ? err.message : 'Restore failed');
    } finally {
      setCheckBusy(false);
    }
  };

  const readyMcpTargets = state.selfConfig.targets
    .filter((t) => t.status !== 'applied')
    .map((t) => t.path);

  const daemonOk = doctor?.daemon_ok ?? readiness?.daemon_ok ?? true;
  const dispatchReady = doctor?.dispatch_ready ?? readiness?.dispatch_ready ?? false;

  return (
    <div className="space-y-12 pb-20">
      {/* Header */}
      <div className="flex flex-wrap items-end justify-between gap-4 border-b border-zinc-200 dark:border-zinc-800 pb-6">
        <div className="space-y-1.5">
          <div className="text-xs font-mono text-indigo-600 dark:text-indigo-400 font-medium">
            Onboarding · Scoped fnox Trust · Lazy Skill Vaults
          </div>
          <h1 className="text-2xl sm:text-3xl font-semibold text-zinc-950 dark:text-white tracking-tight text-balance">
            Setup, Workspace Trust &amp; Prompt Library
          </h1>
          <p className="text-sm text-zinc-600 dark:text-zinc-400 max-w-2xl">
            Wire local agents to Lingonberry MCP, verify workspace SHA-256 manifests for isolated{' '}
            <code className="font-mono text-xs">fnox</code> profiles, and browse cold skill vaults
            and reusable prompts without inflating agent context.
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            disabled={busy || doctorLoading}
            onClick={() => void runDoctorCheck(doctorCwd)}
            className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-[#111114] text-xs font-mono hover:bg-zinc-50 dark:hover:bg-zinc-800 whitespace-nowrap shrink-0"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${doctorLoading ? 'animate-spin' : ''}`} />
            <span>Run Doctor Check</span>
          </button>
          <button
            type="button"
            onClick={onNavigateDocs}
            className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-[#111114] text-xs font-mono hover:bg-zinc-50 dark:hover:bg-zinc-800 whitespace-nowrap shrink-0"
          >
            <span>CLI &amp; API Reference</span>
          </button>
        </div>
      </div>

      {/* 1. Readiness KPI Strip */}
      <section className="space-y-4">
        <div className="grid grid-cols-2 lg:grid-cols-4 border border-zinc-200 dark:border-zinc-800 rounded-xl bg-white dark:bg-[#111114] divide-y lg:divide-y-0 lg:divide-x divide-zinc-200 dark:divide-zinc-800">
          <div className="p-5 space-y-1">
            <div className="text-xs text-zinc-500 dark:text-zinc-400">Loopback Daemon</div>
            <div className="text-xl font-semibold text-zinc-950 dark:text-white font-mono tabular-nums">
              {daemonOk ? 'Healthy' : 'Offline'}
            </div>
            <div className="text-xs text-zinc-500 font-mono">
              127.0.0.1:{doctor?.port ?? 8799} · {doctor?.token_ok ?? true ? 'token 0600' : 'no token'}
            </div>
          </div>

          <div className="p-5 space-y-1">
            <div className="text-xs text-zinc-500 dark:text-zinc-400">Dispatch Readiness</div>
            <div className="text-xl font-semibold text-zinc-950 dark:text-white font-mono tabular-nums">
              {dispatchReady ? 'Ready' : 'Needs Keys'}
            </div>
            <div className="text-xs text-zinc-500 font-mono tabular-nums">
              {readiness?.free_keys_count ?? 0} free · {readiness?.agents_count ?? 0} CLIs · pi{' '}
              {readiness?.pi_installed ? 'on' : 'missing'}
            </div>
          </div>

          <div className="p-5 space-y-1">
            <div className="text-xs text-zinc-500 dark:text-zinc-400">Cold Skill Vault Index</div>
            <div className="text-xl font-semibold text-zinc-950 dark:text-white font-mono tabular-nums">
              {totalIndexed} skills
            </div>
            <div className="text-xs text-zinc-500 font-mono tabular-nums">
              FTS5 lazy lookup · {prompts.length} prompts
            </div>
          </div>

          <div className="p-5 space-y-1">
            <div className="text-xs text-zinc-500 dark:text-zinc-400">MCP &amp; Hygiene</div>
            <div className="text-xl font-semibold text-zinc-950 dark:text-white font-mono tabular-nums">
              {(readiness?.mcp_configured_agents ?? []).length} wired
            </div>
            <div className="text-xs text-zinc-500 font-mono truncate">
              {(readiness?.mcp_configured_agents ?? []).join(' · ') || 'none wired yet'}
            </div>
          </div>
        </div>

        {/* Context Bloat Audit & Cold Archive Vault (lingonberry check) */}
        <div className="rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] divide-y divide-zinc-200 dark:divide-zinc-800">
          <div className="p-4 flex flex-wrap items-center justify-between gap-3">
            <div>
              <div className="flex items-center gap-2">
                <Archive className="w-4 h-4 text-indigo-600 dark:text-indigo-400" />
                <h2 className="text-sm font-semibold text-zinc-950 dark:text-white">
                  Pre-Flight Context Audit &amp; Cold Archive Vault (lingonberry check)
                </h2>
              </div>
              <p className="text-xs text-zinc-500 dark:text-zinc-400 mt-0.5">
                Detects bloated AGENTS/CLAUDE instructions, unused/duplicate skills, and moves approved stale items into{' '}
                <code className="font-mono">~/.lingonberry/archive/skills/</code> without deleting them.
              </p>
            </div>

            <div className="flex items-center gap-2">
              <button
                type="button"
                disabled={checkBusy}
                onClick={() => void runContextCheck(doctorCwd)}
                className="px-3 py-1.5 rounded-lg border border-zinc-200 dark:border-zinc-700 text-xs font-mono hover:bg-zinc-50 dark:hover:bg-zinc-800 whitespace-nowrap shrink-0"
              >
                {checkBusy ? 'Scanning…' : 'Scan Bloat'}
              </button>
              <button
                type="button"
                disabled={
                  checkBusy ||
                  !checkReport ||
                  checkReport.findings.filter((f) => f.kind !== 'bloated_config').length === 0
                }
                onClick={() =>
                  void handleArchiveSkills(
                    (checkReport?.findings ?? [])
                      .filter((f) => f.kind !== 'bloated_config')
                      .map((f) => f.name)
                  )
                }
                className="px-3.5 py-1.5 rounded-lg bg-zinc-950 hover:bg-zinc-800 dark:bg-zinc-100 dark:hover:bg-white text-white dark:text-zinc-950 text-xs font-semibold disabled:opacity-40 whitespace-nowrap shrink-0"
              >
                Archive All Flagged
              </button>
            </div>
          </div>

          {checkReport && (
            <div className="p-4 grid lg:grid-cols-12 gap-5 items-start">
              <div className="lg:col-span-7 space-y-2.5">
                <div className="text-xs font-mono text-zinc-500 dark:text-zinc-400 tabular-nums">
                  Always-loaded ~{checkReport.summary.always_loaded_tokens} tok · Reclaimable ~
                  {checkReport.summary.reclaimable_tokens} tok · {checkReport.findings.length}{' '}
                  finding(s)
                </div>

                {checkReport.findings.length === 0 ? (
                  <div className="p-3.5 rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800 text-xs font-mono text-emerald-700 dark:text-emerald-400">
                    Clean — no stale, duplicate, or oversized skills flagged for this workspace.
                  </div>
                ) : (
                  <div className="rounded-lg border border-zinc-200 dark:border-zinc-800 divide-y divide-zinc-200 dark:divide-zinc-800">
                    {checkReport.findings.map((finding) => (
                      <div
                        key={`${finding.kind}-${finding.name}`}
                        className="p-3 flex items-center justify-between gap-3 text-xs"
                      >
                        <div className="min-w-0 space-y-0.5">
                          <div className="font-mono font-semibold text-zinc-950 dark:text-white truncate">
                            {finding.name}{' '}
                            <span className="font-normal text-zinc-500">
                              · {finding.kind} · ~{finding.est_tokens} tok
                            </span>
                          </div>
                          <div className="text-zinc-600 dark:text-zinc-400">{finding.reason}</div>
                        </div>
                        {finding.kind !== 'bloated_config' && (
                          <button
                            type="button"
                            disabled={checkBusy}
                            onClick={() => void handleArchiveSkills([finding.name])}
                            className="px-2.5 py-1 rounded-md border border-zinc-200 dark:border-zinc-700 font-mono hover:bg-zinc-50 dark:hover:bg-zinc-800 shrink-0"
                          >
                            Archive
                          </button>
                        )}
                      </div>
                    ))}
                  </div>
                )}
              </div>

              <div className="lg:col-span-5 space-y-2.5">
                <div className="text-xs font-mono text-zinc-500 dark:text-zinc-400 tabular-nums">
                  Cold Archive Vault ({checkReport.archived.length} stored)
                </div>
                <div className="rounded-lg border border-zinc-200 dark:border-zinc-800 bg-zinc-50 dark:bg-[#09090B] divide-y divide-zinc-200 dark:divide-zinc-800">
                  {checkReport.archived.length === 0 ? (
                    <div className="p-3.5 text-xs font-mono text-zinc-500">
                      Nothing archived yet.
                    </div>
                  ) : (
                    checkReport.archived.map((item) => (
                      <div
                        key={item.id}
                        className="p-3 flex items-center justify-between gap-2 text-xs font-mono"
                      >
                        <div className="min-w-0 truncate">
                          <div className="font-semibold text-zinc-950 dark:text-white truncate">
                            {item.name}
                          </div>
                          <div className="text-[11px] text-zinc-500 truncate">
                            ~{item.est_tokens} tok · {item.original_path}
                          </div>
                        </div>
                        <button
                          type="button"
                          disabled={checkBusy}
                          onClick={() => void handleRestoreArchived(item.name)}
                          className="inline-flex items-center gap-1 px-2.5 py-1 rounded-md border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-zinc-800 hover:bg-zinc-100 dark:hover:bg-zinc-700 shrink-0"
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
          )}
        </div>

        {/* Native MCP Wiring & Hygiene Controls */}
        <div className="grid lg:grid-cols-12 gap-6 items-start">
          <div className="lg:col-span-7 rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] divide-y divide-zinc-200 dark:divide-zinc-800">
            <div className="p-4 flex flex-wrap items-center justify-between gap-3">
              <div>
                <h2 className="text-sm font-semibold text-zinc-950 dark:text-white">
                  Native Agent MCP &amp; Hook Targets
                </h2>
                <p className="text-xs text-zinc-500 dark:text-zinc-400 mt-0.5">
                  Optional, reversible wiring for 5 lean MCP tools (lb_brief, lb_skill, lb_run, lb_fanout, lb_status) and UserPromptSubmit brief hook without clobbering configs.
                </p>
              </div>
              <button
                type="button"
                disabled={busy || readyMcpTargets.length === 0}
                onClick={() => {
                  void onApplySelfConfig(readyMcpTargets);
                  onShowToast(`Applied ${readyMcpTargets.length} MCP/hook target(s)`);
                }}
                className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg bg-zinc-950 hover:bg-zinc-800 dark:bg-zinc-100 dark:hover:bg-white text-white dark:text-zinc-950 text-xs font-semibold disabled:opacity-40 whitespace-nowrap shrink-0"
              >
                <Wrench className="w-3.5 h-3.5" />
                <span>
                  {readyMcpTargets.length > 0
                    ? `Wire ${readyMcpTargets.length} Pending Target(s)`
                    : 'All MCP Targets Wired'}
                </span>
              </button>
            </div>

            {state.selfConfig.targets.map((target) => (
              <div key={target.path} className="p-4 flex items-start justify-between gap-4">
                <div className="min-w-0 space-y-1">
                  <div className="text-xs font-semibold text-zinc-950 dark:text-white">
                    {target.target}
                  </div>
                  <div className="text-xs font-mono text-zinc-500 dark:text-zinc-400 truncate">
                    {target.path} · {target.scope}
                  </div>
                  <div className="text-xs text-zinc-600 dark:text-zinc-400">{target.reason}</div>
                </div>
                <div className="shrink-0 flex items-center gap-2">
                  <span className="text-xs font-mono text-zinc-500">
                    {target.status === 'applied' ? 'applied' : 'ready'}
                  </span>
                  {target.status !== 'applied' ? (
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => void onApplySelfConfig([target.path])}
                      className="px-3 py-1.5 rounded-md border border-zinc-200 dark:border-zinc-700 text-xs font-mono hover:bg-zinc-50 dark:hover:bg-zinc-800 whitespace-nowrap shrink-0"
                    >
                      Apply
                    </button>
                  ) : (
                    <Check className="w-4 h-4 text-emerald-600 dark:text-emerald-400" />
                  )}
                </div>
              </div>
            ))}
          </div>

          {/* Right: Doctor Scope & Data Hygiene */}
          <div className="lg:col-span-5 space-y-6">
            <div className="rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] p-5 space-y-4">
              <div className="flex items-center justify-between gap-2">
                <h2 className="text-sm font-semibold text-zinc-950 dark:text-white">
                  Doctor &amp; Data Hygiene Sweep
                </h2>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void onRescan()}
                  className="px-2.5 py-1 rounded-md border border-zinc-200 dark:border-zinc-700 text-xs font-mono hover:bg-zinc-50 dark:hover:bg-zinc-800 whitespace-nowrap shrink-0"
                >
                  Rescan Pool
                </button>
              </div>

              <div className="space-y-2">
                <label className="block text-xs font-mono text-zinc-500 dark:text-zinc-400">
                  Doctor target workspace
                </label>
                <div className="flex items-center gap-2">
                  <input
                    type="text"
                    value={doctorCwd}
                    onChange={(e) => setDoctorCwd(e.target.value)}
                    placeholder="~/Developer/my-project"
                    className="flex-1 h-9 px-3 rounded-lg border border-zinc-200 dark:border-zinc-700 bg-zinc-50 dark:bg-[#09090B] font-mono text-xs"
                  />
                  <button
                    type="button"
                    disabled={doctorLoading}
                    onClick={() => void runDoctorCheck(doctorCwd)}
                    className="px-3 h-9 rounded-lg border border-zinc-200 dark:border-zinc-700 text-xs font-mono hover:bg-zinc-50 dark:hover:bg-zinc-800 whitespace-nowrap shrink-0"
                  >
                    Inspect
                  </button>
                </div>
                {doctor?.workspace_trust && (
                  <div className="text-xs font-mono text-zinc-600 dark:text-zinc-400 pt-1">
                    {doctor.workspace_trust.trusted ? 'Trusted' : 'Untrusted'} ·{' '}
                    {doctor.workspace_trust.reason}
                  </div>
                )}
              </div>

              <div className="pt-3 border-t border-zinc-200 dark:border-zinc-800 space-y-3">
                <div className="flex items-center justify-between gap-3">
                  <div>
                    <div className="text-xs font-semibold text-zinc-950 dark:text-white">
                      Retention &amp; Memory Deduplication
                    </div>
                    <div className="text-xs text-zinc-500 dark:text-zinc-400">
                      Prunes stale runs (&gt;30d), orphaned worktrees (&gt;7d), and 24h duplicate MEMORY notes.
                    </div>
                  </div>
                  <button
                    type="button"
                    disabled={hygieneBusy}
                    onClick={() => void handleHygiene(false)}
                    className="px-3 py-1.5 rounded-lg bg-zinc-950 hover:bg-zinc-800 dark:bg-zinc-100 dark:hover:bg-white text-white dark:text-zinc-950 text-xs font-semibold whitespace-nowrap shrink-0"
                  >
                    {hygieneBusy ? 'Sweeping…' : 'Run Hygiene'}
                  </button>
                </div>

                {hygieneReport && (
                  <div className="text-xs font-mono text-zinc-600 dark:text-zinc-400 tabular-nums">
                    Pruned {hygieneReport.pruned_runs} runs · {hygieneReport.pruned_receipts}{' '}
                    receipts · {hygieneReport.pruned_worktrees} worktrees ·{' '}
                    {hygieneReport.deduped_memory_lines} duplicate notes
                  </div>
                )}
              </div>
            </div>
          </div>
        </div>
      </section>

      {/* 2. Trusted Workspaces & Scoped fnox Isolation */}
      <section className="space-y-4">
        <div className="flex flex-wrap items-end justify-between gap-4">
          <div>
            <h2 className="text-lg font-semibold text-zinc-950 dark:text-white tracking-tight">
              Trusted Workspaces &amp; Scoped fnox Profiles
            </h2>
            <p className="text-sm text-zinc-600 dark:text-zinc-400">
              Non-global project <code className="font-mono text-xs">fnox.toml</code> and{' '}
              <code className="font-mono text-xs">.env</code> manifests are verified by SHA-256 before
              resolving isolated <code className="font-mono text-xs">fnox_proj:&lt;hash&gt;</code> key slots.
            </p>
          </div>
        </div>

        <div className="rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] divide-y divide-zinc-200 dark:divide-zinc-800">
          <form onSubmit={(e) => void handleTrustSubmit(e)} className="p-4 grid md:grid-cols-12 gap-3">
            <div className="md:col-span-6">
              <label htmlFor="trust-ws-path" className="sr-only">
                Workspace directory path
              </label>
              <input
                id="trust-ws-path"
                type="text"
                value={wsPath}
                onChange={(e) => setWsPath(e.target.value)}
                placeholder="~/Developer/payments-service"
                className="w-full h-9 px-3 rounded-lg border border-zinc-200 dark:border-zinc-700 bg-zinc-50 dark:bg-[#09090B] font-mono text-xs"
              />
            </div>
            <div className="md:col-span-4">
              <label htmlFor="trust-ws-profiles" className="sr-only">
                fnox profiles
              </label>
              <input
                id="trust-ws-profiles"
                type="text"
                value={wsProfiles}
                onChange={(e) => setWsProfiles(e.target.value)}
                placeholder="staging,dev"
                className="w-full h-9 px-3 rounded-lg border border-zinc-200 dark:border-zinc-700 bg-zinc-50 dark:bg-[#09090B] font-mono text-xs"
              />
            </div>
            <div className="md:col-span-2">
              <button
                type="submit"
                disabled={busy || !wsPath.trim()}
                className="w-full h-9 inline-flex items-center justify-center gap-1.5 px-3 rounded-lg bg-zinc-950 hover:bg-zinc-800 dark:bg-zinc-100 dark:hover:bg-white text-white dark:text-zinc-950 text-xs font-semibold disabled:opacity-40 whitespace-nowrap shrink-0"
              >
                <FolderLock className="w-3.5 h-3.5" />
                <span>Trust Workspace</span>
              </button>
            </div>
          </form>

          {trustedWorkspaces.length === 0 ? (
            <div className="p-8 text-center space-y-2">
              <div className="text-sm font-medium text-zinc-950 dark:text-white">
                No trusted workspaces registered yet
              </div>
              <p className="text-xs text-zinc-500 dark:text-zinc-400">
                Add a project path above to allow non-interactive <code className="font-mono">fnox</code>{' '}
                resolution scoped strictly to that directory hash.
              </p>
            </div>
          ) : (
            trustedWorkspaces.map((ws) => (
              <div key={ws.project_hash} className="p-4 flex flex-wrap items-center justify-between gap-4">
                <div className="min-w-0 space-y-1">
                  <div className="text-xs font-mono font-semibold text-zinc-950 dark:text-white truncate">
                    {ws.path}
                  </div>
                  <div className="text-xs font-mono text-zinc-500 dark:text-zinc-400 tabular-nums">
                    hash {ws.project_hash} · sha256 {ws.config_sha256.slice(0, 12)} · profiles{' '}
                    {ws.profiles.length > 0 ? ws.profiles.join(', ') : 'default'}
                  </div>
                </div>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void onRevokeWorkspace(ws.path)}
                  className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md border border-zinc-200 dark:border-zinc-700 text-xs font-mono text-zinc-700 dark:text-zinc-300 hover:bg-zinc-50 dark:hover:bg-zinc-800 whitespace-nowrap shrink-0"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                  <span>Revoke</span>
                </button>
              </div>
            ))
          )}
        </div>
      </section>

      {/* 3. Cold Skill Vault Explorer & Prompt Library */}
      <section className="grid lg:grid-cols-12 gap-6 items-start">
        {/* Cold Skill FTS5 Search & Lazy Reader */}
        <div className="lg:col-span-6 rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] divide-y divide-zinc-200 dark:divide-zinc-800">
          <div className="p-5 space-y-3">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <Layers className="w-4 h-4 text-indigo-600 dark:text-indigo-400" />
                <h2 className="text-sm font-semibold text-zinc-950 dark:text-white">
                  Cold Skill Vault Index
                </h2>
              </div>
              <span className="text-xs font-mono text-zinc-500 tabular-nums">
                {totalIndexed} indexed
              </span>
            </div>

            <div className="flex items-center gap-2">
              <input
                type="text"
                aria-label="Skill vault directories"
                value={vaultsText}
                onChange={(e) => setVaultsText(e.target.value)}
                placeholder="~/cold-skills-vault, ~/.agent-skills"
                className="flex-1 h-9 px-3 rounded-lg border border-zinc-200 dark:border-zinc-700 bg-zinc-50 dark:bg-[#09090B] font-mono text-xs"
              />
              <button
                type="button"
                disabled={busy}
                onClick={() => void handleSaveVaults()}
                className="px-3 h-9 rounded-lg border border-zinc-200 dark:border-zinc-700 text-xs font-mono hover:bg-zinc-50 dark:hover:bg-zinc-800 whitespace-nowrap shrink-0"
              >
                Reindex Vaults
              </button>
            </div>

            <div className="relative">
              <Search className="w-3.5 h-3.5 text-zinc-400 absolute left-3 top-2.5" />
              <input
                type="text"
                aria-label="Search cold skills"
                value={skillQuery}
                onChange={(e) => {
                  const v = e.target.value;
                  setSkillQuery(v);
                  void runSkillQuery(v);
                }}
                placeholder="Search uninstalled skills by keyword (rust, fnox, swiftui…)"
                className="w-full h-9 pl-8 pr-3 rounded-lg border border-zinc-200 dark:border-zinc-700 bg-zinc-50 dark:bg-[#09090B] font-mono text-xs"
              />
            </div>
          </div>

          <div className="divide-y divide-zinc-200 dark:divide-zinc-800 max-h-72 overflow-y-auto">
            {skillsLoading ? (
              <div className="p-4 text-xs font-mono text-zinc-500">Searching cold FTS5 index…</div>
            ) : skillHits.length === 0 ? (
              <div className="p-6 text-center space-y-1">
                <div className="text-xs font-medium text-zinc-950 dark:text-white">
                  No skills match "{skillQuery}"
                </div>
                <div className="text-xs text-zinc-500">
                  Clear the query or add another vault folder above to index uninstalled skills.
                </div>
              </div>
            ) : (
              skillHits.map((skill) => (
                <button
                  key={skill.id}
                  type="button"
                  onClick={() => void handleOpenSkill(skill.id)}
                  className="w-full text-left p-4 hover:bg-zinc-50 dark:hover:bg-zinc-900/50 transition-colors space-y-1"
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-xs font-semibold font-mono text-zinc-950 dark:text-white">
                      {skill.name}
                    </span>
                    <span className="text-xs font-mono text-zinc-500 tabular-nums shrink-0">
                      {skill.source} · ~{skill.token_estimate} tok
                    </span>
                  </div>
                  <div className="text-xs text-zinc-600 dark:text-zinc-400 line-clamp-2">
                    {skill.description}
                  </div>
                </button>
              ))
            )}
          </div>

          {selectedSkillDoc && (
            <div className="p-4 bg-zinc-50 dark:bg-[#09090B] space-y-2">
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-mono font-semibold text-zinc-950 dark:text-white">
                  {selectedSkillDoc.name}
                </span>
                <span className="text-xs font-mono text-zinc-500 tabular-nums">
                  {skillDocLoading ? 'loading…' : `${selectedSkillDoc.total_bytes} B`}
                </span>
              </div>
              <pre className="text-xs font-mono text-zinc-700 dark:text-zinc-300 whitespace-pre-wrap max-h-48 overflow-y-auto">
                {selectedSkillDoc.body}
              </pre>
            </div>
          )}
        </div>

        {/* Prompt Library Workbench */}
        <div className="lg:col-span-6 rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] divide-y divide-zinc-200 dark:divide-zinc-800">
          <div className="p-5 space-y-3">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <Sparkles className="w-4 h-4 text-indigo-600 dark:text-indigo-400" />
                <h2 className="text-sm font-semibold text-zinc-950 dark:text-white">
                  Prompt Library Workbench
                </h2>
              </div>
              <span className="text-xs font-mono text-zinc-500 tabular-nums">
                {prompts.length} templates
              </span>
            </div>

            <div className="flex items-center gap-1 p-1 rounded-lg bg-zinc-100 dark:bg-[#09090B] overflow-x-auto">
              {PROMPT_CATEGORIES.map((cat) => (
                <button
                  key={cat}
                  type="button"
                  onClick={() => setPromptCategory(cat)}
                  className={`px-2.5 py-1 rounded-md text-xs font-mono transition-colors whitespace-nowrap shrink-0 ${
                    promptCategory === cat
                      ? 'bg-white dark:bg-zinc-800 text-zinc-950 dark:text-white font-semibold'
                      : 'text-zinc-600 dark:text-zinc-400 hover:text-zinc-950 dark:hover:text-white'
                  }`}
                >
                  {cat}
                </button>
              ))}
            </div>

            <div className="relative">
              <Search className="w-3.5 h-3.5 text-zinc-400 absolute left-3 top-2.5" />
              <input
                type="text"
                aria-label="Filter prompt templates"
                value={promptSearch}
                onChange={(e) => setPromptSearch(e.target.value)}
                placeholder="Filter prompt templates…"
                className="w-full h-9 pl-8 pr-3 rounded-lg border border-zinc-200 dark:border-zinc-700 bg-zinc-50 dark:bg-[#09090B] font-mono text-xs"
              />
            </div>
          </div>

          <div className="divide-y divide-zinc-200 dark:divide-zinc-800 max-h-52 overflow-y-auto">
            {promptsLoading ? (
              <div className="p-4 text-xs font-mono text-zinc-500">Loading templates…</div>
            ) : prompts.length === 0 ? (
              <div className="p-6 text-center text-xs text-zinc-500">
                No prompt templates match this category/filter.
              </div>
            ) : (
              prompts.map((tpl) => {
                const active = selectedTemplate?.id === tpl.id;
                return (
                  <button
                    key={tpl.id}
                    type="button"
                    onClick={() => {
                      setSelectedPromptId(tpl.id);
                      const seeded: Record<string, string> = {};
                      for (const v of tpl.variables) {
                        seeded[v] = promptVars[v] ?? '';
                      }
                      setPromptVars((prev) => ({ ...seeded, ...prev }));
                    }}
                    className={`w-full text-left p-3.5 transition-colors space-y-1 ${
                      active
                        ? 'bg-zinc-50 dark:bg-zinc-900/70'
                        : 'hover:bg-zinc-50 dark:hover:bg-zinc-900/40'
                    }`}
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-xs font-semibold text-zinc-950 dark:text-white">
                        {tpl.title}
                      </span>
                      <span className="text-xs font-mono text-zinc-500 shrink-0">
                        {tpl.category} · gate {tpl.recommended_gate}
                      </span>
                    </div>
                    <div className="text-xs text-zinc-600 dark:text-zinc-400">
                      {tpl.description}
                    </div>
                  </button>
                );
              })
            )}
          </div>

          {selectedTemplate && (
            <div className="p-4 space-y-3 bg-zinc-50 dark:bg-[#09090B]">
              {selectedTemplate.variables.length > 0 && (
                <div className="grid grid-cols-2 gap-2.5">
                  {selectedTemplate.variables.map((v) => (
                    <div key={v}>
                      <label className="block text-[11px] font-mono text-zinc-500 mb-1">
                        {v}
                      </label>
                      <input
                        type="text"
                        value={promptVars[v] ?? ''}
                        onChange={(e) =>
                          setPromptVars((prev) => ({ ...prev, [v]: e.target.value }))
                        }
                        placeholder={`<${v}>`}
                        className="w-full h-8 px-2.5 rounded-md border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-[#111114] font-mono text-xs"
                      />
                    </div>
                  ))}
                </div>
              )}

              <div className="p-3 rounded-lg border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] text-xs font-mono text-zinc-800 dark:text-zinc-200 whitespace-pre-wrap">
                {rendered?.rendered_prompt ?? selectedTemplate.template}
              </div>

              <div className="flex flex-wrap items-center justify-between gap-2">
                <span className="text-xs font-mono text-zinc-500">
                  gate {rendered?.recommended_gate ?? selectedTemplate.recommended_gate} ·{' '}
                  {(rendered?.capabilities ?? selectedTemplate.capabilities).join(', ')}
                </span>
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    disabled={busy || !rendered}
                    onClick={() => {
                      if (!rendered) return;
                      void onRoutePrompt({
                        prompt: rendered.rendered_prompt,
                        caller: 'web:library',
                        worktree: true,
                      });
                      onShowToast(`Computed routing receipt for ${rendered.title}`);
                    }}
                    className="px-3 py-1.5 rounded-lg border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-[#111114] text-xs font-mono hover:bg-zinc-50 dark:hover:bg-zinc-800 whitespace-nowrap shrink-0"
                  >
                    Route Dry-Run
                  </button>
                  <button
                    type="button"
                    disabled={busy || !rendered}
                    onClick={() => {
                      if (!rendered) return;
                      void onFanoutPrompt({
                        prompt: rendered.rendered_prompt,
                        caller: 'web:library',
                        worktree: true,
                      });
                      onShowToast(`Dispatched parallel fanout for ${rendered.title}`);
                    }}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-zinc-950 hover:bg-zinc-800 dark:bg-zinc-100 dark:hover:bg-white text-white dark:text-zinc-950 text-xs font-semibold whitespace-nowrap shrink-0"
                  >
                    <Play className="w-3 h-3" />
                    <span>Dispatch Fanout</span>
                  </button>
                </div>
              </div>
            </div>
          )}
        </div>
      </section>
    </div>
  );
};
