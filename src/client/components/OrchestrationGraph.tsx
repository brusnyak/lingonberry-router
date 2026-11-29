import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { DispatchEvent, LiveWorker, SessionRow, WorkerStatus } from '../../types';

interface OrchestrationGraphProps {
  workers: WorkerStatus[];
  workersLive: LiveWorker[];
  sessions: SessionRow[];
  dispatchEvents?: DispatchEvent[];
  activeSessionId: string | null;
  onSelectSession?: (sessionId: string) => void;
}

type Pt = { x: number; y: number };
type Edge = { id: string; d: string; live: boolean };

function curve(a: Pt, b: Pt): string {
  const dx = (b.x - a.x) / 2;
  return `M ${a.x} ${a.y} C ${a.x + dx} ${a.y}, ${b.x - dx} ${b.y}, ${b.x} ${b.y}`;
}

function sameEdges(a: Edge[], b: Edge[]): boolean {
  return (
    a.length === b.length &&
    a.every((e, i) => e.id === b[i].id && e.d === b[i].d && e.live === b[i].live)
  );
}

export const OrchestrationGraph: React.FC<OrchestrationGraphProps> = ({
  workers,
  workersLive,
  sessions,
  dispatchEvents = [],
  activeSessionId,
  onSelectSession,
}) => {
  const activeSessions = sessions.filter((s) => s.state === 'running' || s.state === 'leased');
  const recentEvents = dispatchEvents.slice(0, 6);

  // Callers = who initiated work (left column). Derived from live runs & recent dispatch events.
  const callers = Array.from(
    new Set(
      [...activeSessions, ...workersLive, ...recentEvents]
        .map((x) => x.caller)
        .filter((c): c is string => Boolean(c) && c !== 'shell')
    )
  ).slice(0, 5);
  if (callers.length === 0 && sessions.length > 0) {
    callers.push(sessions[0].caller ?? 'shell');
  }

  // Workers = who executes (right column). From live workers, active sessions, or cooling slots.
  const liveWorkerIds = new Set(
    workersLive.flatMap((w) => [w.worker, w.key].filter((v): v is string => Boolean(v)))
  );
  const activeWorkerIds = new Set([
    ...activeSessions.flatMap((s) => [s.worker, s.key].filter((v): v is string => Boolean(v))),
    ...recentEvents.flatMap((e) => [e.worker, e.key_name].filter((v): v is string => Boolean(v))),
  ]);
  const allWorkerIds = new Set([...liveWorkerIds, ...activeWorkerIds]);
  const displayWorkers = workers
    .filter((w) => allWorkerIds.has(w.name) || w.status === 'down' || (w.inflight ?? 0) > 0)
    .slice(0, 6);

  const passedCount = sessions.filter((s) => s.state === 'done').length;
  const blockedCount = sessions.filter(
    (s) => s.state === 'blocked' || s.state === 'escalated' || s.state === 'failed'
  ).length;
  const runningCount = workersLive.length;

  const boxRef = useRef<HTMLDivElement>(null);
  const hubRef = useRef<HTMLDivElement>(null);
  const callerRefs = useRef(new Map<string, HTMLButtonElement>());
  const workerRefs = useRef(new Map<string, HTMLLIElement>());
  const [edges, setEdges] = useState<Edge[]>([]);

  const measure = () => {
    const box = boxRef.current;
    const hub = hubRef.current;
    if (!box || !hub) return;
    const origin = box.getBoundingClientRect();
    const rel = (r: DOMRect, x: number): Pt => ({
      x: x - origin.left,
      y: r.top + r.height / 2 - origin.top,
    });
    const hr = hub.getBoundingClientRect();
    const hubPt: Pt = {
      x: hr.left + hr.width / 2 - origin.left,
      y: hr.top + hr.height / 2 - origin.top,
    };

    const next: Edge[] = [];
    for (const caller of callers) {
      const el = callerRefs.current.get(caller);
      if (!el) continue;
      const r = el.getBoundingClientRect();
      next.push({ id: `c-${caller}`, d: curve(rel(r, r.right), hubPt), live: runningCount > 0 });
    }
    for (const w of displayWorkers) {
      const el = workerRefs.current.get(w.name);
      if (!el) continue;
      const r = el.getBoundingClientRect();
      const isLive = liveWorkerIds.has(w.name) || (w.inflight ?? 0) > 0;
      next.push({ id: `w-${w.name}`, d: curve(hubPt, rel(r, r.left)), live: isLive });
    }
    setEdges((prev) => (sameEdges(prev, next) ? prev : next));
  };

  useLayoutEffect(() => {
    measure();
  });
  const measureRef = useRef(measure);
  measureRef.current = measure;
  useEffect(() => {
    const box = boxRef.current;
    if (!box || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => measureRef.current());
    ro.observe(box);
    return () => ro.disconnect();
  }, []);

  const hasFlow = callers.length > 0 || displayWorkers.length > 0;

  return (
    <section className="rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] p-5">
      <div className="flex flex-wrap items-baseline justify-between gap-2 mb-4 pb-3 border-b border-zinc-200 dark:border-zinc-800">
        <h2 className="text-xs font-mono font-semibold uppercase tracking-wider text-zinc-700 dark:text-zinc-200">
          Live Orchestration Topology
        </h2>
        <span className="text-[11px] font-mono tabular-nums text-zinc-500 dark:text-zinc-400">
          {passedCount} pass · {runningCount} active · {blockedCount} gate · {recentEvents.length} events
        </span>
      </div>

      <div
        ref={boxRef}
        className="relative grid grid-cols-[1fr_auto_1fr] items-center gap-x-8 min-h-[140px]"
      >
        <svg
          className="pointer-events-none absolute inset-0 w-full h-full overflow-visible"
          aria-hidden="true"
        >
          {edges.map((e) => (
            <path
              key={e.id}
              d={e.d}
              fill="none"
              stroke="currentColor"
              strokeWidth={e.live ? 1.6 : 1.1}
              strokeLinecap="round"
              className={
                e.live
                  ? 'text-indigo-500 dark:text-indigo-400'
                  : 'text-zinc-300 dark:text-zinc-700'
              }
              strokeDasharray={e.live ? '5 5' : undefined}
              style={e.live ? { animation: 'dash 1.1s linear infinite' } : undefined}
            />
          ))}
        </svg>

        {/* Callers: who initiated the work */}
        <ul className="relative flex flex-col gap-2 min-w-0">
          {callers.length === 0 && !hasFlow && (
            <li className="py-1 text-[11px] font-mono text-zinc-500 dark:text-zinc-400">
              No active callers
            </li>
          )}
          {callers.map((caller) => {
            const linked = sessions.find((s) => s.caller === caller && s.state !== 'done');
            const isSelected = Boolean(linked && activeSessionId === linked.id);
            const btnCls = isSelected
              ? 'text-zinc-950 dark:text-white bg-indigo-500/10'
              : 'text-zinc-700 dark:text-zinc-300 hover:text-zinc-950 dark:hover:text-white hover:bg-zinc-100 dark:hover:bg-zinc-800/60';
            const disabledCls = linked ? '' : 'cursor-default';
            return (
              <li key={caller}>
                <button
                  type="button"
                  ref={(el) => {
                    if (el) callerRefs.current.set(caller, el);
                    else callerRefs.current.delete(caller);
                  }}
                  onClick={() => linked && onSelectSession?.(linked.id)}
                  disabled={!linked}
                  className={`flex items-center justify-between gap-2 w-full rounded-lg border border-zinc-200 dark:border-zinc-800 bg-zinc-50 dark:bg-[#09090B] px-3 py-1.5 text-[11px] font-mono transition-colors ${btnCls} ${disabledCls}`}
                >
                  <span className="truncate">{caller}</span>
                  <span className="text-[10px] text-zinc-400 shrink-0">
                    {linked ? 'live' : 'recent'}
                  </span>
                </button>
              </li>
            );
          })}
        </ul>

        {/* Router: single hub. Every dispatch passes through it. */}
        <div className="relative flex items-center justify-center">
          <div
            ref={hubRef}
            title="lingonberry-core · 127.0.0.1:8799"
            className={`px-3.5 py-2 rounded-lg border font-mono text-[11px] font-semibold text-center whitespace-nowrap ${
              runningCount > 0
                ? 'border-indigo-500/50 bg-indigo-500/10 text-indigo-600 dark:text-indigo-400'
                : 'border-zinc-200 dark:border-zinc-700 bg-zinc-50 dark:bg-[#09090B] text-zinc-800 dark:text-zinc-200'
            }`}
          >
            <div>Router</div>
            <div className="text-[10px] font-normal text-zinc-500 dark:text-zinc-400 tabular-nums">
              127.0.0.1:8799
            </div>
          </div>
        </div>

        {/* Workers: who executes */}
        <ul className="relative flex flex-col gap-1.5 min-w-0">
          {displayWorkers.length === 0 && !hasFlow && (
            <li className="py-1 text-[11px] font-mono text-zinc-500 dark:text-zinc-400">
              {workers.length === 0 ? 'No workers discovered' : 'All workers idle'}
            </li>
          )}
          {displayWorkers.map((w) => {
            const live = liveWorkerIds.has(w.name) || (w.inflight ?? 0) > 0;
            const down = w.status === 'down';
            return (
              <li
                key={w.name}
                ref={(el) => {
                  if (el) workerRefs.current.set(w.name, el);
                  else workerRefs.current.delete(w.name);
                }}
                className="flex items-center justify-between gap-3 rounded-lg border border-zinc-200 dark:border-zinc-800 bg-zinc-50 dark:bg-[#09090B] px-3 py-1.5"
              >
                <span className="text-[11px] font-mono truncate text-zinc-900 dark:text-zinc-100">
                  {w.name}
                </span>
                <span
                  className={`text-[10.5px] font-mono tabular-nums shrink-0 ${
                    down
                      ? 'text-red-600 dark:text-red-400'
                      : live
                        ? 'text-indigo-600 dark:text-indigo-400 font-semibold'
                        : 'text-emerald-600 dark:text-emerald-400'
                  }`}
                >
                  {down ? `cooling ${w.cooling_remaining_s ?? 0}s` : live ? 'active' : 'ready'}
                </span>
              </li>
            );
          })}
        </ul>
      </div>

      {hasFlow && (
        <p className="mt-3 text-[10.5px] font-mono text-zinc-500 dark:text-zinc-400 text-center tabular-nums">
          {callers.length} caller → router → {displayWorkers.filter((w) => w.status !== 'down').length} healthy worker
        </p>
      )}
    </section>
  );
};

