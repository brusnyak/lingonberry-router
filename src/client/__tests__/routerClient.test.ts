import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
  archiveSkillsToVault,
  createGraphSpec,
  fetchCheckReport,
  fetchDoctor,
  getDefaultSkillVaults,
  fetchPrompts,
  loadRouterState,
  readSkill,
  renderPrompt,
  restoreArchivedSkill,
  revokeWorkspaceTrust,
  runGraphSpec,
  runHygieneSweep,
  searchSkills,
  trustWorkspace,
} from '../lib/routerClient';

describe('routerClient static-preview sandbox & API contracts', () => {
  beforeEach(() => {
    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new Error('offline')));
  });

  it('loads snapshot with readiness, cold skills count, and prompt templates', async () => {
    const state = await loadRouterState();
    expect(state.mode).toBe('static-preview');
    expect(state.snapshot.readiness?.daemon_ok).toBe(true);
    expect(state.snapshot.readiness?.dispatch_ready).toBe(true);
    expect((state.snapshot.indexed_skills_count ?? 0) > 0).toBe(true);
    expect((state.snapshot.prompt_templates_count ?? 0) >= 8).toBe(true);
    expect(
      state.selfConfig.targets.some((t) => t.scope === 'native-mcp' && t.path === '~/.claude.json')
    ).toBe(true);
  });

  it('supports cold skill search and on-demand body reading', async () => {
    const hits = await searchSkills('fnox');
    expect(hits.results.length).toBeGreaterThan(0);
    const fnoxSkill = hits.results.find((s) => s.name === 'fnox-secret-hygiene');
    expect(fnoxSkill).toBeDefined();

    const doc = await readSkill(fnoxSkill!.id);
    expect(doc.body).toContain('FNOX_NON_INTERACTIVE=1');
    expect(doc.truncated).toBe(false);
  });

  it('filters prompts by category and renders variables', async () => {
    const secPrompts = await fetchPrompts('security');
    expect(secPrompts.length).toBeGreaterThan(0);
    expect(secPrompts.every((p) => p.category === 'security')).toBe(true);

    const rendered = await renderPrompt('parallel-fanout-audit', {
      target: 'core/src/mcp.rs',
      focus: 'concurrency',
    });
    expect(rendered.rendered_prompt).toContain('core/src/mcp.rs');
    expect(rendered.missing_variables).toHaveLength(0);
  });

  it('tracks workspace SHA-256 trust and doctor verification cleanly', async () => {
    const untrustedDoc = await fetchDoctor('~/Developer/unverified-repo');
    expect(untrustedDoc.workspace_trust?.trusted).toBe(false);

    const nextState = await trustWorkspace('~/Developer/unverified-repo', ['staging', 'dev']);
    expect(
      nextState.snapshot.trusted_workspaces?.some(
        (w) => w.path === '~/Developer/unverified-repo' && w.profiles.includes('staging')
      )
    ).toBe(true);

    const trustedDoc = await fetchDoctor('~/Developer/unverified-repo');
    expect(trustedDoc.workspace_trust?.trusted).toBe(true);

    const afterRevoke = await revokeWorkspaceTrust('~/Developer/unverified-repo');
    expect(
      afterRevoke.snapshot.trusted_workspaces?.some((w) => w.path === '~/Developer/unverified-repo')
    ).toBe(false);
  });

  it('runs hygiene sweep and rejects unbounded GraphBuilder cycles', async () => {
    const report = await runHygieneSweep(true);
    expect(report.vacuumed).toBe(true);
    expect(report.pruned_runs).toBeGreaterThanOrEqual(0);

    await expect(
      createGraphSpec({
        name: 'Bad Cycle',
        description: 'Should fail validation',
        nodes: [
          { id: 'a', label: 'A', kind: 'agent', x: 0, y: 0 },
          { id: 'b', label: 'B', kind: 'agent', x: 100, y: 0 },
        ],
        edges: [
          { from: 'a', to: 'b', condition: 'always', max_iterations: 1 },
          { from: 'b', to: 'a', condition: 'always', max_iterations: 1 },
        ],
      })
    ).rejects.toThrow(/Unbounded cycle/i);

    const validState = await createGraphSpec({
      name: 'Valid Checkpoint Flow',
      description: 'Valid DAG',
      nodes: [{ id: 'cp', label: 'Approve', kind: 'human_checkpoint', prompt: 'Go?', x: 0, y: 0 }],
      edges: [],
    });
    const created = validState.snapshot.graphs![0];
    const runningState = await runGraphSpec(created.id);
    expect(runningState.snapshot.graph_executions?.[0].graph_id).toBe(created.id);
  });

  it('returns the default skill vault paths as an immutable copy', () => {
    const vaults = getDefaultSkillVaults();
    expect(vaults).toEqual(['~/.agent-skills', '~/.lingonberry/harness/skills', '~/cold-skills-vault']);
    expect(Array.isArray(vaults)).toBe(true);
    // mutating the result must not affect the sandbox or subsequent calls
    vaults.push('~/should-not-leak');
    expect(getDefaultSkillVaults()).toEqual(['~/.agent-skills', '~/.lingonberry/harness/skills', '~/cold-skills-vault']);
  });

  it('audits workspace context bloat and reversibly archives/restores stale skills', async () => {
    const initial = await fetchCheckReport('.', 'fix auth middleware', 30);
    expect(initial.findings.length).toBeGreaterThan(0);
    expect(initial.brief?.abstained).toBe(false);

    const archivable = initial.findings.find((f) => f.kind !== 'bloated_config');
    expect(archivable).toBeDefined();

    const archivedRes = await archiveSkillsToVault([archivable!.name], '.');
    expect(archivedRes.ok).toBe(true);
    expect(archivedRes.archived.some((a) => a.name === archivable!.name)).toBe(true);
    expect(
      archivedRes.report.findings.some((f) => f.name === archivable!.name)
    ).toBe(false);

    const restoredRes = await restoreArchivedSkill(archivable!.name, '.');
    expect(restoredRes.ok).toBe(true);
    expect(restoredRes.restored.name).toBe(archivable!.name);
    expect(
      restoredRes.report.archived.some((a) => a.name === archivable!.name)
    ).toBe(false);
  });
});
