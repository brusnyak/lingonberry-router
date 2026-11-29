import React, { useMemo, useState } from 'react';
import {
  CheckCircle2,
  Copy,
  GitBranch,
  PauseCircle,
  Play,
  Plus,
  RotateCcw,
  ShieldCheck,
  Sparkles,
  XCircle,
} from 'lucide-react';
import type {
  ChopEvalReport,
  EdgeCondition,
  GraphEdge,
  GraphExecutionState,
  GraphNode,
  GraphNodeKind,
  GraphSpec,
} from '../../types';
import {
  chopPromptStructurally,
  computeCriticalPath,
  exportGraphDot,
  exportGraphMermaid,
  runChopEval as runLocalChopEval,
} from '../lib/chopEval';

interface GraphBuilderPanelProps {
  graphs: GraphSpec[];
  executions: GraphExecutionState[];
  busy: boolean;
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
  onRunChopEval?: () => Promise<ChopEvalReport>;
}

const NODE_KIND_LABEL: Record<GraphNodeKind, string> = {
  agent: 'Agent',
  gate: 'Gate',
  human_checkpoint: 'Checkpoint',
  nested_graph: 'Subgraph',
};

const CONDITION_LABEL: Record<EdgeCondition, string> = {
  always: 'always',
  gate_passed: 'gate_passed',
  output_contains: 'output_contains',
  on_failure_retry: 'on_failure_retry',
};

export const GraphBuilderPanel: React.FC<GraphBuilderPanelProps> = ({
  graphs,
  executions,
  busy,
  onCreateGraph,
  onRunGraph,
  onResumeGraph,
  onRunChopEval,
}) => {
  const [selectedId, setSelectedId] = useState<string>(graphs[0]?.id ?? '');
  const [builderOpen, setBuilderOpen] = useState(false);
  const [chopOpen, setChopOpen] = useState(false);
  const [chopInput, setChopInput] = useState(
    '1. Update core/src/server.rs status endpoint; 2. Wire src/client/App.tsx; 3. Verify cargo test and vitest'
  );
  const [exportFormat, setExportFormat] = useState<'none' | 'mermaid' | 'dot'>('none');
  const [copiedExport, setCopiedExport] = useState(false);
  const [evalReport, setEvalReport] = useState<ChopEvalReport | null>(null);
  const [evalBusy, setEvalBusy] = useState(false);
  const [draftName, setDraftName] = useState('Custom Gate & Review Pipeline');
  const [draftDescription, setDraftDescription] = useState(
    'Plan -> Patch -> Test Gate (retry <= 2) -> Owner Signoff'
  );
  const [draftNodes, setDraftNodes] = useState<GraphNode[]>([
    {
      id: 'draft_plan',
      label: 'Design Spec',
      kind: 'agent',
      prompt: 'Outline scoped diff and invariants',
      sandbox_tier: 'seatbelt',
      x: 70,
      y: 90,
    },
    {
      id: 'draft_gate',
      label: 'Compile Gate',
      kind: 'gate',
      gate_cmd: 'build',
      sandbox_tier: 'seatbelt',
      x: 310,
      y: 90,
    },
    {
      id: 'draft_review',
      label: 'Human Checkpoint',
      kind: 'human_checkpoint',
      prompt: 'Approve build artifacts before merge',
      x: 560,
      y: 90,
    },
  ]);
  const [draftEdges, setDraftEdges] = useState<GraphEdge[]>([
    { from: 'draft_plan', to: 'draft_gate', condition: 'always', max_iterations: 1 },
    { from: 'draft_gate', to: 'draft_review', condition: 'gate_passed', max_iterations: 1 },
  ]);
  const [newNodeLabel, setNewNodeLabel] = useState('');
  const [newNodeKind, setNewNodeKind] = useState<GraphNodeKind>('agent');
  const [edgeFrom, setEdgeFrom] = useState('draft_gate');
  const [edgeTo, setEdgeTo] = useState('draft_plan');
  const [edgeCondition, setEdgeCondition] = useState<EdgeCondition>('on_failure_retry');
  const [edgeMaxIters, setEdgeMaxIters] = useState(2);
  const [builderError, setBuilderError] = useState<string | null>(null);
  const [checkpointNote, setCheckpointNote] = useState('');

  const activeGraph = useMemo(
    () => graphs.find((g) => g.id === selectedId) ?? graphs[0] ?? null,
    [graphs, selectedId]
  );

  const latestExec = useMemo(() => {
    if (!activeGraph) return executions[0] ?? null;
    return executions.find((e) => e.graph_id === activeGraph.id) ?? null;
  }, [executions, activeGraph]);

  const waitingCheckpointExec = useMemo(
    () => executions.find((e) => e.status === 'waiting_human' && e.waiting_checkpoint) ?? null,
    [executions]
  );

  const handleAddNode = () => {
    const label = newNodeLabel.trim();
    if (!label) return;
    const id = label
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '_')
      .replace(/^_|_$/g, '')
      .slice(0, 20);
    if (!id || draftNodes.some((n) => n.id === id)) {
      setBuilderError('Provide a unique node label.');
      return;
    }
    const col = draftNodes.length % 4;
    const row = Math.floor(draftNodes.length / 4);
    setDraftNodes((prev) => [
      ...prev,
      {
        id,
        label,
        kind: newNodeKind,
        prompt: newNodeKind === 'gate' ? undefined : `Execute ${label}`,
        gate_cmd: newNodeKind === 'gate' ? 'test' : undefined,
        sandbox_tier: 'seatbelt',
        x: 70 + col * 210,
        y: 80 + row * 110,
      },
    ]);
    setNewNodeLabel('');
    setBuilderError(null);
  };

  const handleAddEdge = () => {
    if (!edgeFrom || !edgeTo) return;
    setDraftEdges((prev) => [
      ...prev,
      {
        from: edgeFrom,
        to: edgeTo,
        condition: edgeCondition,
        max_iterations: edgeCondition === 'on_failure_retry' ? Math.max(0, edgeMaxIters) : 1,
      },
    ]);
    setBuilderError(null);
  };

  const handleSaveGraph = async (e: React.FormEvent) => {
    e.preventDefault();
    setBuilderError(null);
    try {
      await onCreateGraph({
        name: draftName,
        description: draftDescription,
        max_global_iterations: 8,
        nodes: draftNodes,
        edges: draftEdges,
      });
      setBuilderOpen(false);
    } catch (err) {
      setBuilderError(err instanceof Error ? err.message : 'Graph validation failed.');
    }
  };

  const renderGraph = builderOpen
    ? {
        id: 'draft',
        name: draftName,
        description: draftDescription,
        sha256_digest: 'draft-preview',
        max_global_iterations: 8,
        nodes: draftNodes,
        edges: draftEdges,
      }
    : activeGraph;

  const criticalPath = useMemo(
    () => (renderGraph ? computeCriticalPath(renderGraph) : null),
    [renderGraph]
  );

  const exportedText = useMemo(() => {
    if (!renderGraph || exportFormat === 'none') return '';
    return exportFormat === 'dot'
      ? exportGraphDot(renderGraph)
      : exportGraphMermaid(renderGraph);
  }, [renderGraph, exportFormat]);

  const handleAutoChopPrompt = async (e: React.FormEvent) => {
    e.preventDefault();
    setBuilderError(null);
    const chopped = chopPromptStructurally(chopInput, 4);
    if (!chopped) {
      setBuilderError(
        'Provide at least 2 semi-colon/numbered clauses or 2 distinct workspace paths to chop into disjoint branches.'
      );
      return;
    }
    await onCreateGraph({
      name: chopped.name,
      description: chopped.description,
      max_global_iterations: chopped.max_global_iterations,
      nodes: chopped.nodes,
      edges: chopped.edges,
    });
    setChopOpen(false);
  };

  const handleRunEval = async () => {
    setEvalBusy(true);
    try {
      const report = onRunChopEval ? await onRunChopEval() : runLocalChopEval(false);
      setEvalReport(report);
    } finally {
      setEvalBusy(false);
    }
  };

  const handleCopyExport = async () => {
    if (!exportedText) return;
    try {
      await navigator.clipboard.writeText(exportedText);
      setCopiedExport(true);
      setTimeout(() => setCopiedExport(false), 1800);
    } catch {
      setCopiedExport(false);
    }
  };

  const nodePositions = useMemo(() => {
    const map = new Map<string, { x: number; y: number }>();
    if (!renderGraph) return map;
    renderGraph.nodes.forEach((n, idx) => {
      const col = idx % 4;
      const row = Math.floor(idx / 4);
      const x = n.x > 0 ? Math.min(720, Math.max(24, n.x)) : 40 + col * 200;
      const y = n.y > 0 ? Math.min(220, Math.max(24, n.y)) : 44 + row * 96;
      map.set(n.id, { x, y });
    });
    return map;
  }, [renderGraph]);

  return (
    <section className="rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] overflow-hidden">
      {/* Header */}
      <div className="px-6 py-4 border-b border-zinc-200 dark:border-zinc-800 flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-2">
          <GitBranch className="w-4 h-4 text-indigo-600 dark:text-indigo-400 shrink-0" />
          <h2 className="text-sm font-semibold text-zinc-950 dark:text-white">
            GraphBuilder DAG &amp; Checkpoint Execution
          </h2>
        </div>

        <div className="flex flex-wrap items-center gap-2 font-mono text-[11px]">
          {graphs.map((g) => {
            const active = !builderOpen && activeGraph?.id === g.id;
            return (
              <button
                key={g.id}
                type="button"
                onClick={() => {
                  setBuilderOpen(false);
                  setSelectedId(g.id);
                }}
                className={`px-2.5 py-1 rounded-md border transition-colors whitespace-nowrap shrink-0 ${
                  active
                    ? 'bg-zinc-950 dark:bg-zinc-100 text-white dark:text-zinc-950 border-transparent font-semibold'
                    : 'bg-zinc-50 dark:bg-[#09090B] text-zinc-600 dark:text-zinc-300 border-zinc-200 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800'
                }`}
              >
                {g.name}
              </button>
            );
          })}
          <button
            type="button"
            onClick={() => {
              setChopOpen((v) => !v);
              setBuilderOpen(false);
              setBuilderError(null);
            }}
            className={`px-2.5 py-1 rounded-md border inline-flex items-center gap-1 whitespace-nowrap shrink-0 ${
              chopOpen
                ? 'border-indigo-500/40 bg-indigo-500/10 text-indigo-600 dark:text-indigo-400 font-semibold'
                : 'border-zinc-200 dark:border-zinc-700 text-zinc-700 dark:text-zinc-300 hover:bg-zinc-50 dark:hover:bg-zinc-800'
            }`}
          >
            <Sparkles className="w-3 h-3" />
            <span>{chopOpen ? 'Close Chop' : 'Auto-Chop'}</span>
          </button>
          <button
            type="button"
            onClick={() => {
              setBuilderOpen((v) => !v);
              setChopOpen(false);
              setBuilderError(null);
            }}
            className={`px-2.5 py-1 rounded-md border inline-flex items-center gap-1 whitespace-nowrap shrink-0 ${
              builderOpen
                ? 'border-indigo-500/40 bg-indigo-500/10 text-indigo-600 dark:text-indigo-400 font-semibold'
                : 'border-zinc-200 dark:border-zinc-700 text-zinc-700 dark:text-zinc-300 hover:bg-zinc-50 dark:hover:bg-zinc-800'
            }`}
          >
            <Plus className="w-3 h-3" />
            <span>{builderOpen ? 'Close Builder' : 'New Graph'}</span>
          </button>
          {!builderOpen && activeGraph && (
            <button
              type="button"
              disabled={busy}
              onClick={() => void onRunGraph(activeGraph.id)}
              className="px-3 py-1 rounded-md bg-zinc-950 hover:bg-zinc-800 dark:bg-zinc-100 dark:hover:bg-white text-white dark:text-zinc-950 font-semibold inline-flex items-center gap-1.5 whitespace-nowrap shrink-0 transition-colors"
            >
              <Play className="w-3 h-3" />
              <span>Run Graph</span>
            </button>
          )}
        </div>
      </div>

      {/* Structural Prompt Auto-Chopper Bar */}
      {chopOpen && (
        <form
          onSubmit={handleAutoChopPrompt}
          className="px-6 py-4 border-b border-zinc-200 dark:border-zinc-800 bg-zinc-50/70 dark:bg-[#09090B]/60 space-y-2.5 text-xs"
        >
          <div className="flex flex-wrap items-center justify-between gap-2 font-mono text-[11px] text-zinc-500 dark:text-zinc-400">
            <span>Structural Prompt Chopper · Disjoint PathLeases (0 planning tokens)</span>
            <button
              type="button"
              disabled={evalBusy}
              onClick={() => void handleRunEval()}
              className="px-2.5 py-1 rounded border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-[#111114] text-zinc-800 dark:text-zinc-200 hover:bg-zinc-100 dark:hover:bg-zinc-800 whitespace-nowrap shrink-0"
            >
              {evalBusy ? 'Running Eval…' : 'Run 20-Prompt Benchmark'}
            </button>
          </div>
          <div className="flex flex-col sm:flex-row gap-2">
            <input
              type="text"
              value={chopInput}
              onChange={(e) => setChopInput(e.target.value)}
              placeholder="1. Edit core/src/server.rs; 2. Wire src/client/App.tsx; 3. Run cargo test…"
              className="flex-1 h-9 px-3 rounded-lg border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-[#111114] font-mono text-xs text-zinc-950 dark:text-white"
            />
            <button
              type="submit"
              disabled={busy}
              className="px-4 h-9 rounded-lg bg-zinc-950 hover:bg-zinc-800 dark:bg-zinc-100 dark:hover:bg-white text-white dark:text-zinc-950 font-mono text-xs font-semibold whitespace-nowrap shrink-0"
            >
              Chop into Disjoint DAG
            </button>
          </div>
          {builderError && (
            <div className="text-[11px] font-mono text-red-600 dark:text-red-400">
              {builderError}
            </div>
          )}
        </form>
      )}

      {/* Waiting Human Checkpoint Banner */}
      {waitingCheckpointExec && waitingCheckpointExec.waiting_checkpoint && (
        <div className="px-6 py-4 bg-indigo-50/80 dark:bg-indigo-950/30 border-b border-indigo-200 dark:border-indigo-900/50 flex flex-col lg:flex-row lg:items-center justify-between gap-3">
          <div className="space-y-0.5 min-w-0">
            <div className="flex items-center gap-2 text-xs font-mono font-semibold text-indigo-700 dark:text-indigo-300">
              <PauseCircle className="w-4 h-4 shrink-0" />
              <span>
                Checkpoint Paused · {waitingCheckpointExec.graph_name} ·{' '}
                {waitingCheckpointExec.waiting_checkpoint.label}
              </span>
            </div>
            <p className="text-xs text-zinc-700 dark:text-zinc-300">
              {waitingCheckpointExec.waiting_checkpoint.message}
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2 shrink-0">
            <input
              type="text"
              value={checkpointNote}
              onChange={(e) => setCheckpointNote(e.target.value)}
              placeholder="Optional sign-off note…"
              className="h-8 px-2.5 rounded-md border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-[#09090B] text-xs font-mono w-44"
            />
            <button
              type="button"
              disabled={busy}
              onClick={() => {
                void onResumeGraph(
                  waitingCheckpointExec.graph_id,
                  waitingCheckpointExec.execution_id,
                  'approve',
                  checkpointNote || undefined
                );
                setCheckpointNote('');
              }}
              className="px-3 py-1.5 rounded-md bg-emerald-600 hover:bg-emerald-700 text-white text-xs font-mono font-semibold inline-flex items-center gap-1 whitespace-nowrap shrink-0"
            >
              <CheckCircle2 className="w-3.5 h-3.5" />
              <span>Approve &amp; Resume</span>
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => {
                void onResumeGraph(
                  waitingCheckpointExec.graph_id,
                  waitingCheckpointExec.execution_id,
                  'reject',
                  checkpointNote || 'Rejected by operator'
                );
                setCheckpointNote('');
              }}
              className="px-3 py-1.5 rounded-md border border-red-300 dark:border-red-800 text-red-600 dark:text-red-400 hover:bg-red-50 dark:hover:bg-red-950/40 text-xs font-mono inline-flex items-center gap-1 whitespace-nowrap shrink-0"
            >
              <XCircle className="w-3.5 h-3.5" />
              <span>Reject</span>
            </button>
          </div>
        </div>
      )}

      {/* Custom Graph Builder Form */}
      {builderOpen && (
        <form
          onSubmit={handleSaveGraph}
          className="px-6 py-4 border-b border-zinc-200 dark:border-zinc-800 bg-zinc-50/70 dark:bg-[#09090B]/60 space-y-4 text-xs"
        >
          <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
            <div>
              <label className="block font-mono text-[11px] text-zinc-500 dark:text-zinc-400 mb-1">
                Graph Name
              </label>
              <input
                type="text"
                value={draftName}
                onChange={(e) => setDraftName(e.target.value)}
                className="w-full h-8 px-2.5 rounded-md border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-[#111114] font-mono text-zinc-950 dark:text-white"
              />
            </div>
            <div>
              <label className="block font-mono text-[11px] text-zinc-500 dark:text-zinc-400 mb-1">
                Description
              </label>
              <input
                type="text"
                value={draftDescription}
                onChange={(e) => setDraftDescription(e.target.value)}
                className="w-full h-8 px-2.5 rounded-md border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-[#111114] font-mono text-zinc-950 dark:text-white"
              />
            </div>
          </div>

          <div className="grid grid-cols-1 lg:grid-cols-2 gap-3">
            <div className="flex flex-wrap items-center gap-2 font-mono">
              <input
                type="text"
                value={newNodeLabel}
                onChange={(e) => setNewNodeLabel(e.target.value)}
                placeholder="New node label…"
                className="flex-1 min-w-[140px] h-8 px-2.5 rounded-md border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-[#111114]"
              />
              <select
                value={newNodeKind}
                onChange={(e) => setNewNodeKind(e.target.value as GraphNodeKind)}
                className="h-8 px-2 rounded-md border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-[#111114]"
              >
                <option value="agent">Agent</option>
                <option value="gate">Gate</option>
                <option value="human_checkpoint">Human Checkpoint</option>
                <option value="nested_graph">Nested Graph</option>
              </select>
              <button
                type="button"
                onClick={handleAddNode}
                className="px-3 h-8 rounded-md border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-[#111114] hover:bg-zinc-100 dark:hover:bg-zinc-800 whitespace-nowrap shrink-0"
              >
                Add Node
              </button>
            </div>

            <div className="flex flex-wrap items-center gap-1.5 font-mono">
              <select
                value={edgeFrom}
                onChange={(e) => setEdgeFrom(e.target.value)}
                className="h-8 px-2 rounded-md border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-[#111114]"
              >
                {draftNodes.map((n) => (
                  <option key={n.id} value={n.id}>
                    from: {n.id}
                  </option>
                ))}
              </select>
              <select
                value={edgeTo}
                onChange={(e) => setEdgeTo(e.target.value)}
                className="h-8 px-2 rounded-md border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-[#111114]"
              >
                {draftNodes.map((n) => (
                  <option key={n.id} value={n.id}>
                    to: {n.id}
                  </option>
                ))}
              </select>
              <select
                value={edgeCondition}
                onChange={(e) => setEdgeCondition(e.target.value as EdgeCondition)}
                className="h-8 px-2 rounded-md border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-[#111114]"
              >
                <option value="always">always</option>
                <option value="gate_passed">gate_passed</option>
                <option value="output_contains">output_contains</option>
                <option value="on_failure_retry">on_failure_retry</option>
              </select>
              {edgeCondition === 'on_failure_retry' && (
                <input
                  type="number"
                  min={0}
                  max={5}
                  value={edgeMaxIters}
                  onChange={(e) => setEdgeMaxIters(Number(e.target.value))}
                  title="max_iterations (set 0 to test cycle validation error)"
                  className="w-12 h-8 px-2 rounded-md border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-[#111114] tabular-nums"
                />
              )}
              <button
                type="button"
                onClick={handleAddEdge}
                className="px-3 h-8 rounded-md border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-[#111114] hover:bg-zinc-100 dark:hover:bg-zinc-800 whitespace-nowrap shrink-0"
              >
                Add Edge
              </button>
            </div>
          </div>

          {builderError && (
            <div className="p-2.5 rounded-md bg-red-50 dark:bg-red-950/40 border border-red-200 dark:border-red-900/60 font-mono text-[11px] text-red-700 dark:text-red-300">
              Validation Error: {builderError}
            </div>
          )}

          <div className="flex flex-wrap items-center justify-between gap-2 font-mono text-[11px]">
            <span className="text-zinc-500 dark:text-zinc-400">
              Cycle guard rejects loops lacking an <code className="text-zinc-700 dark:text-zinc-200">on_failure_retry</code> edge with max_iterations &ge; 1.
            </span>
            <button
              type="submit"
              disabled={busy}
              className="px-4 py-1.5 rounded-md bg-zinc-950 hover:bg-zinc-800 dark:bg-zinc-100 dark:hover:bg-white text-white dark:text-zinc-950 font-semibold whitespace-nowrap shrink-0"
            >
              Compile &amp; Save Graph
            </button>
          </div>
        </form>
      )}

      {/* Visual DAG Canvas */}
      {renderGraph && (
        <div className="p-6 space-y-4">
          <div className="flex flex-wrap items-baseline justify-between gap-2 text-xs font-mono">
            <span className="text-zinc-600 dark:text-zinc-400">{renderGraph.description}</span>
            <span className="text-[11px] text-zinc-400 dark:text-zinc-500 tabular-nums">
              sha256:{renderGraph.sha256_digest.slice(0, 12)} · max_waves:{renderGraph.max_global_iterations}
            </span>
          </div>

          <div className="relative w-full overflow-x-auto rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800 p-4">
            <div className="relative min-w-[780px] h-[200px]">
              <svg
                viewBox="0 0 860 200"
                className="absolute inset-0 w-full h-full pointer-events-none"
                aria-hidden="true"
              >
                <defs>
                  <marker
                    id="graph-arrow"
                    markerWidth="8"
                    markerHeight="8"
                    refX="7"
                    refY="3"
                    orient="auto"
                  >
                    <path d="M0,0 L0,6 L7,3 z" fill="currentColor" />
                  </marker>
                </defs>
                {renderGraph.edges.map((edge, idx) => {
                  const fromPos = nodePositions.get(edge.from);
                  const toPos = nodePositions.get(edge.to);
                  if (!fromPos || !toPos) return null;
                  const x1 = fromPos.x + 150;
                  const y1 = fromPos.y + 28;
                  const x2 = toPos.x;
                  const y2 = toPos.y + 28;
                  const isBackEdge = x2 < x1;
                  const d = isBackEdge
                    ? `M ${fromPos.x + 75} ${fromPos.y + 58} C ${fromPos.x + 75} ${fromPos.y + 108}, ${toPos.x + 75} ${toPos.y + 108}, ${toPos.x + 75} ${toPos.y + 58}`
                    : `M ${x1} ${y1} C ${x1 + 36} ${y1}, ${x2 - 36} ${y2}, ${x2} ${y2}`;
                  const isRetry = edge.condition === 'on_failure_retry';
                  const midX = isBackEdge ? (fromPos.x + toPos.x) / 2 + 75 : (x1 + x2) / 2;
                  const midY = isBackEdge ? Math.max(fromPos.y, toPos.y) + 96 : (y1 + y2) / 2 - 8;
                  return (
                    <g
                      key={`${edge.from}-${edge.to}-${idx}`}
                      className={
                        isRetry
                          ? 'text-amber-500 dark:text-amber-400'
                          : 'text-indigo-500/80 dark:text-indigo-400/80'
                      }
                    >
                      <path
                        d={d}
                        fill="none"
                        stroke="currentColor"
                        strokeWidth={isRetry ? 1.4 : 1.6}
                        strokeDasharray={isRetry ? '4 4' : undefined}
                        markerEnd="url(#graph-arrow)"
                      />
                      <text
                        x={midX}
                        y={midY}
                        textAnchor="middle"
                        className="fill-zinc-500 dark:fill-zinc-400 text-[9.5px] font-mono"
                      >
                        {CONDITION_LABEL[edge.condition]}
                        {isRetry ? ` (max ${edge.max_iterations})` : ''}
                      </text>
                    </g>
                  );
                })}
              </svg>

              {renderGraph.nodes.map((node) => {
                const pos = nodePositions.get(node.id) ?? { x: 40, y: 40 };
                const res = latestExec?.node_results[node.id];
                const isWaiting =
                  latestExec?.status === 'waiting_human' &&
                  latestExec.waiting_checkpoint?.node_id === node.id;
                const isActive = latestExec?.active_node_ids.includes(node.id);
                const isDone = latestExec?.completed_node_ids.includes(node.id);

                return (
                  <div
                    key={node.id}
                    style={{ left: `${pos.x}px`, top: `${pos.y}px` }}
                    className={`absolute w-[150px] rounded-lg border px-3 py-2 bg-white dark:bg-[#111114] font-mono transition-colors ${
                      isWaiting
                        ? 'border-indigo-500 ring-2 ring-indigo-500/20'
                        : isActive
                          ? 'border-indigo-500/70'
                          : isDone
                            ? 'border-emerald-500/60'
                            : 'border-zinc-200 dark:border-zinc-700'
                    }`}
                  >
                    <div className="flex items-center justify-between gap-1 text-[10px]">
                      <span
                        className={
                          node.kind === 'human_checkpoint'
                            ? 'text-indigo-600 dark:text-indigo-400 font-semibold'
                            : node.kind === 'gate'
                              ? 'text-emerald-600 dark:text-emerald-400 font-semibold'
                              : 'text-zinc-500 dark:text-zinc-400'
                        }
                      >
                        {NODE_KIND_LABEL[node.kind]}
                      </span>
                      <span className="tabular-nums text-zinc-400">
                        {isWaiting
                          ? 'paused'
                          : res
                            ? res.status
                            : node.gate_cmd ?? node.sandbox_tier ?? 'ready'}
                      </span>
                    </div>
                    <div className="text-[11px] font-semibold text-zinc-950 dark:text-white truncate mt-0.5">
                      {node.label}
                    </div>
                  </div>
                );
              })}
            </div>
          </div>

          {/* Critical Path Summary & Graph Export Strip */}
          {criticalPath && (
            <div className="pt-2 border-t border-zinc-200 dark:border-zinc-800 flex flex-wrap items-center justify-between gap-3 text-[11px] font-mono tabular-nums">
              <div className="flex flex-wrap items-center gap-x-2 text-zinc-600 dark:text-zinc-300">
                <span className="font-semibold text-zinc-950 dark:text-white">
                  CPM Critical Path
                </span>
                <span aria-hidden="true">·</span>
                <span>{criticalPath.wave_count} waves</span>
                <span aria-hidden="true">·</span>
                <span>est {(criticalPath.total_est_ms / 1000).toFixed(1)}s</span>
                <span aria-hidden="true">·</span>
                <span className="text-indigo-600 dark:text-indigo-400">
                  {criticalPath.critical_node_ids.join(' → ')}
                </span>
              </div>
              <div className="flex items-center gap-1.5">
                {(['mermaid', 'dot'] as const).map((fmt) => (
                  <button
                    key={fmt}
                    type="button"
                    onClick={() => setExportFormat((prev) => (prev === fmt ? 'none' : fmt))}
                    className={`px-2 py-1 rounded border transition-colors ${
                      exportFormat === fmt
                        ? 'bg-zinc-950 dark:bg-zinc-100 text-white dark:text-zinc-950 border-transparent font-semibold'
                        : 'border-zinc-200 dark:border-zinc-700 text-zinc-600 dark:text-zinc-300 hover:bg-zinc-50 dark:hover:bg-zinc-800'
                    }`}
                  >
                    {fmt === 'mermaid' ? 'Mermaid' : 'DOT'}
                  </button>
                ))}
                <button
                  type="button"
                  disabled={evalBusy}
                  onClick={() => void handleRunEval()}
                  className="px-2 py-1 rounded border border-zinc-200 dark:border-zinc-700 text-zinc-600 dark:text-zinc-300 hover:bg-zinc-50 dark:hover:bg-zinc-800"
                >
                  {evalBusy ? 'Evaluating…' : '20-Prompt Eval'}
                </button>
              </div>
            </div>
          )}

          {exportFormat !== 'none' && exportedText && (
            <div className="rounded-lg border border-zinc-200 dark:border-zinc-800 bg-zinc-50 dark:bg-[#09090B] p-3 space-y-2">
              <div className="flex items-center justify-between text-[11px] font-mono text-zinc-500 dark:text-zinc-400">
                <span>{exportFormat === 'mermaid' ? 'Mermaid Flowchart' : 'Graphviz DOT'}</span>
                <button
                  type="button"
                  onClick={() => void handleCopyExport()}
                  className="inline-flex items-center gap-1 text-zinc-700 dark:text-zinc-200 hover:underline"
                >
                  <Copy className="w-3 h-3" />
                  <span>{copiedExport ? 'Copied' : 'Copy'}</span>
                </button>
              </div>
              <pre className="text-[11px] font-mono text-zinc-800 dark:text-zinc-200 overflow-x-auto whitespace-pre">
                {exportedText}
              </pre>
            </div>
          )}

          {evalReport && (
            <div className="rounded-lg border border-zinc-200 dark:border-zinc-800 overflow-hidden">
              <div className="px-4 py-2.5 bg-zinc-50 dark:bg-[#18181B]/70 border-b border-zinc-200 dark:border-zinc-800 flex flex-wrap items-center justify-between gap-2 text-xs font-mono">
                <span className="font-semibold text-zinc-950 dark:text-white">
                  Empirical Prompt Chop Benchmark ({evalReport.cases.length} prompts)
                </span>
                <span className="text-emerald-600 dark:text-emerald-400">
                  Recommended default: {evalReport.recommended_default}
                </span>
              </div>
              <div className="overflow-x-auto">
                <table className="w-full text-left border-collapse text-[11px] font-mono tabular-nums">
                  <thead>
                    <tr className="border-b border-zinc-200 dark:border-zinc-800 text-zinc-500 dark:text-zinc-400">
                      <th className="py-2.5 px-3 font-medium">Strategy</th>
                      <th className="py-2.5 px-3 font-medium text-right">Gate Pass</th>
                      <th className="py-2.5 px-3 font-medium text-right">Avg Makespan</th>
                      <th className="py-2.5 px-3 font-medium text-right">Planner Tokens</th>
                      <th className="py-2.5 px-3 font-medium text-right">Lease Overlaps</th>
                      <th className="py-2.5 px-3 font-medium text-right">Auto-Promoted</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-zinc-200 dark:divide-zinc-800">
                    {evalReport.strategies.map((st) => (
                      <tr key={st.strategy}>
                        <td className="py-2.5 px-3 font-semibold text-zinc-950 dark:text-white">
                          {st.strategy}
                        </td>
                        <td className="py-2.5 px-3 text-right text-emerald-600 dark:text-emerald-400">
                          {Math.round(st.gate_pass_rate * 100)}%
                        </td>
                        <td className="py-2.5 px-3 text-right text-zinc-700 dark:text-zinc-200">
                          {(st.avg_makespan_ms / 1000).toFixed(2)}s
                        </td>
                        <td className="py-2.5 px-3 text-right text-zinc-600 dark:text-zinc-300">
                          {st.total_tokens}
                        </td>
                        <td className="py-2.5 px-3 text-right text-zinc-600 dark:text-zinc-300">
                          {Math.round(st.path_lease_overlap_rate * 100)}%
                        </td>
                        <td className="py-2.5 px-3 text-right text-zinc-600 dark:text-zinc-300">
                          {st.auto_promoted_count}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </div>
          )}

          {/* Latest Graph Execution Status Bar */}
          {latestExec && !builderOpen && (
            <div className="pt-2 border-t border-zinc-200 dark:border-zinc-800 flex flex-wrap items-center justify-between gap-3 text-xs font-mono tabular-nums">
              <div className="flex flex-wrap items-center gap-x-2 text-zinc-600 dark:text-zinc-300">
                <ShieldCheck className="w-3.5 h-3.5 text-emerald-600 dark:text-emerald-400 shrink-0" />
                <span className="font-semibold text-zinc-950 dark:text-white">
                  {latestExec.execution_id}
                </span>
                <span aria-hidden="true">·</span>
                <span>wave {latestExec.current_wave}</span>
                <span aria-hidden="true">·</span>
                <span>
                  {latestExec.completed_node_ids.length}/{renderGraph.nodes.length} nodes complete
                </span>
              </div>
              <div className="flex items-center gap-3">
                <span
                  className={
                    latestExec.status === 'completed'
                      ? 'text-emerald-600 dark:text-emerald-400 font-semibold'
                      : latestExec.status === 'waiting_human'
                        ? 'text-indigo-600 dark:text-indigo-400 font-semibold'
                        : latestExec.status === 'failed'
                          ? 'text-red-600 dark:text-red-400 font-semibold'
                          : 'text-zinc-600 dark:text-zinc-300'
                  }
                >
                  {latestExec.status}
                </span>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void onRunGraph(renderGraph.id)}
                  className="text-zinc-500 hover:text-zinc-950 dark:hover:text-white inline-flex items-center gap-1"
                >
                  <RotateCcw className="w-3 h-3" />
                  <span>Re-run</span>
                </button>
              </div>
            </div>
          )}
        </div>
      )}
    </section>
  );
};
