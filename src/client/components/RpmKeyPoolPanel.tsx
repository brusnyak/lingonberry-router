import React from 'react';
import { Activity, AlertTriangle, KeyRound, RotateCw } from 'lucide-react';
import type { RpmCheckResult, WorkerStatus } from '../../types';

interface RpmKeyPoolPanelProps {
  workers: WorkerStatus[];
  rpmCheck?: RpmCheckResult | null;
  busy: boolean;
  onCheckRpm: (provider?: string) => Promise<void> | void;
  onSimulate429: (provider?: string) => Promise<void> | void;
  onResetKey: (name: string) => Promise<void> | void;
  onAdjustProviderRpm: (provider: string, nextRpm: number) => Promise<void> | void;
}

export const RpmKeyPoolPanel: React.FC<RpmKeyPoolPanelProps> = ({
  workers,
  rpmCheck,
  busy,
  onCheckRpm,
  onSimulate429,
  onResetKey,
  onAdjustProviderRpm,
}) => {
  const keys = rpmCheck?.keys ?? [];
  const totalLimit = rpmCheck?.rpm_limit ?? workers.reduce((s, w) => s + (w.rpm_limit ?? 40), 0);
  const totalUsed = rpmCheck?.rpm_used ?? 0;
  const headroom = rpmCheck?.headroom ?? Math.max(0, totalLimit - totalUsed);
  const usedPct = totalLimit > 0 ? Math.min(100, Math.round((totalUsed / totalLimit) * 100)) : 0;

  return (
    <section className="rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] overflow-hidden">
      <div className="px-6 py-4 border-b border-zinc-200 dark:border-zinc-800 flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-2">
          <KeyRound className="w-4 h-4 text-indigo-600 dark:text-indigo-400 shrink-0" />
          <h2 className="text-sm font-semibold text-zinc-950 dark:text-white">
            LRU Key Rotation &amp; 60s Sliding RPM Guard
          </h2>
        </div>

        <div className="flex flex-wrap items-center gap-2 font-mono text-[11px]">
          <button
            type="button"
            disabled={busy}
            onClick={() => void onCheckRpm('all')}
            className="px-3 py-1 rounded-md border border-zinc-200 dark:border-zinc-700 bg-zinc-50 dark:bg-[#09090B] text-zinc-700 dark:text-zinc-200 hover:bg-zinc-100 dark:hover:bg-zinc-800 inline-flex items-center gap-1.5 whitespace-nowrap shrink-0"
          >
            <Activity className="w-3 h-3" />
            <span>Check RPM Headroom</span>
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => void onSimulate429('all')}
            className="px-3 py-1 rounded-md border border-amber-300 dark:border-amber-800/70 text-amber-700 dark:text-amber-400 hover:bg-amber-50 dark:hover:bg-amber-950/30 inline-flex items-center gap-1.5 whitespace-nowrap shrink-0"
          >
            <AlertTriangle className="w-3 h-3" />
            <span>Simulate 429 Rotation</span>
          </button>
        </div>
      </div>

      {/* Preflight Summary Bar */}
      <div className="px-6 py-3.5 border-b border-zinc-200 dark:border-zinc-800 bg-zinc-50/70 dark:bg-[#09090B]/50 flex flex-wrap items-center justify-between gap-4 font-mono text-xs tabular-nums">
        <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
          <span>
            Pool Headroom:{' '}
            <strong className="text-zinc-950 dark:text-white">
              {headroom} / {totalLimit} RPM
            </strong>
          </span>
          <span aria-hidden="true" className="text-zinc-400">
            ·
          </span>
          <span>
            60s Window:{' '}
            <strong className="text-zinc-950 dark:text-white">
              {totalUsed} req ({usedPct}%)
            </strong>
          </span>
          <span aria-hidden="true" className="text-zinc-400">
            ·
          </span>
          <span>
            Next LRU Candidate:{' '}
            <strong className="text-emerald-600 dark:text-emerald-400">
              {rpmCheck?.recommended_key ?? 'cooling'}
            </strong>
          </span>
        </div>

        <div className="text-[11px] text-zinc-500 dark:text-zinc-400">
          {rpmCheck && !rpmCheck.allowed
            ? `Wait ${rpmCheck.recommended_wait_s}s for cooldown`
            : `${rpmCheck?.cooling_keys ?? 0} slot cooling`}
        </div>
      </div>

      {/* Key Pool Table */}
      <div className="overflow-x-auto">
        <table className="w-full text-left border-collapse text-xs font-mono">
          <thead>
            <tr className="bg-zinc-50 dark:bg-[#18181B]/70 border-b border-zinc-200 dark:border-zinc-800 text-zinc-500 dark:text-zinc-400 text-[10.5px]">
              <th className="py-3 px-5 font-medium">Key Slot</th>
              <th className="py-3 px-4 font-medium">Provider</th>
              <th className="py-3 px-4 font-medium">60s RPM Window</th>
              <th className="py-3 px-4 font-medium">Rate Headers</th>
              <th className="py-3 px-4 font-medium">LRU Priority</th>
              <th className="py-3 px-5 font-medium text-right">Actions</th>
            </tr>
          </thead>
          <tbody className="divide-y divide-zinc-200 dark:divide-zinc-800 tabular-nums">
            {keys.map((k, index) => {
              const pct = k.rpm_limit > 0 ? Math.min(100, Math.round((k.rpm_used / k.rpm_limit) * 100)) : 0;
              const isNext = k.key_name === rpmCheck?.recommended_key;
              const cooling = k.cooling_remaining_s > 0;
              return (
                <tr key={k.key_name} className="hover:bg-zinc-50 dark:hover:bg-zinc-900/40">
                  <td className="py-3 px-5 font-semibold text-zinc-950 dark:text-white whitespace-nowrap">
                    {k.key_name}
                  </td>
                  <td className="py-3 px-4 text-zinc-600 dark:text-zinc-300 whitespace-nowrap">
                    {k.provider}
                  </td>
                  <td className="py-3 px-4 min-w-[170px]">
                    <div className="flex items-center justify-between text-[11px] mb-1">
                      <span className="text-zinc-700 dark:text-zinc-300">
                        {k.rpm_used} / {k.rpm_limit} rpm
                      </span>
                      <span className="text-zinc-400">{k.headroom} left</span>
                    </div>
                    <div className="h-1.5 w-full rounded-full bg-zinc-200 dark:bg-zinc-800 overflow-hidden">
                      <div
                        className={`h-full transition-all ${
                          cooling
                            ? 'bg-red-500'
                            : pct > 80
                              ? 'bg-amber-500'
                              : 'bg-emerald-500'
                        }`}
                        style={{ width: `${Math.max(4, cooling ? 100 : pct)}%` }}
                      />
                    </div>
                  </td>
                  <td className="py-3 px-4 text-[11px] text-zinc-500 dark:text-zinc-400 whitespace-nowrap">
                    {k.observed_rpm_limit != null
                      ? `limit ${k.observed_rpm_limit} · rem ${k.observed_rpm_remaining ?? '?'}`
                      : 'nominal'}
                  </td>
                  <td className="py-3 px-4 whitespace-nowrap">
                    {cooling ? (
                      <span className="text-red-600 dark:text-red-400 font-semibold">
                        cooling {k.cooling_remaining_s}s
                      </span>
                    ) : isNext ? (
                      <span className="text-emerald-600 dark:text-emerald-400 font-semibold">
                        next · LRU #{index + 1}
                      </span>
                    ) : (
                      <span className="text-zinc-500 dark:text-zinc-400">
                        ready · LRU #{index + 1}
                      </span>
                    )}
                  </td>
                  <td className="py-3 px-5 text-right whitespace-nowrap">
                    <div className="inline-flex items-center gap-1.5">
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() =>
                          void onAdjustProviderRpm(k.provider, Math.max(5, k.rpm_limit - 5))
                        }
                        className="w-6 h-6 rounded border border-zinc-200 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800"
                        title="Decrease provider RPM cap by 5"
                      >
                        −
                      </button>
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() =>
                          void onAdjustProviderRpm(k.provider, Math.min(300, k.rpm_limit + 5))
                        }
                        className="w-6 h-6 rounded border border-zinc-200 dark:border-zinc-700 hover:bg-zinc-100 dark:hover:bg-zinc-800"
                        title="Increase provider RPM cap by 5"
                      >
                        +
                      </button>
                      {cooling && (
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => void onResetKey(k.key_name)}
                          className="px-2 py-1 rounded border border-zinc-200 dark:border-zinc-700 text-zinc-700 dark:text-zinc-200 hover:bg-zinc-100 dark:hover:bg-zinc-800 inline-flex items-center gap-1"
                        >
                          <RotateCw className="w-3 h-3" />
                          <span>Clear</span>
                        </button>
                      )}
                    </div>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </section>
  );
};
