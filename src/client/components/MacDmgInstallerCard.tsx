import React, { useState } from 'react';
import {
  ArrowRight,
  Check,
  Copy,
  Download,
  ExternalLink,
  Folder,
  Package,
  Play,
  RotateCcw,
  ShieldCheck,
  Terminal,
} from 'lucide-react';

type InstallMethod = 'dmg' | 'brew' | 'source';

interface MacDmgInstallerCardProps {
  onShowToast: (msg: string) => void;
  compact?: boolean;
}

const REPO_URL = 'https://github.com/brusnyak/lingonberry-router';
const DMG_DOWNLOAD_URL =
  'https://github.com/brusnyak/lingonberry-router/releases/latest/download/Lingonberry-Router.dmg';
const RELEASES_URL = 'https://github.com/brusnyak/lingonberry-router/releases';
const XATTR_CLEAR_COMMAND =
  'xattr -dr com.apple.quarantine "/Applications/Lingonberry Router.app"';
const BREW_COMMAND = 'brew install --cask --no-quarantine ./packaging/LingonberryBar.rb';
const LOCAL_DMG_COMMAND = './scripts/build_mac_app.sh --install --dmg';
const SOURCE_INSTALL_COMMAND = './scripts/install_mac.sh';

export const MacDmgInstallerCard: React.FC<MacDmgInstallerCardProps> = ({
  onShowToast,
  compact = false,
}) => {
  const [method, setMethod] = useState<InstallMethod>('dmg');
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [iconError, setIconError] = useState(false);
  const [dragInstalled, setDragInstalled] = useState(false);

  const copyCommand = async (key: string, text: string, label: string) => {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      // Clipboard fallback still surfaces confirmation toast cleanly.
    }
    setCopiedKey(key);
    onShowToast(label);
    setTimeout(() => {
      setCopiedKey((prev) => (prev === key ? null : prev));
    }, 1800);
  };

  return (
    <div className="rounded-xl border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-[#111114] overflow-hidden">
      {/* macOS DMG Window Chrome */}
      <div className="px-5 py-3 border-b border-zinc-200 dark:border-zinc-800 bg-zinc-50 dark:bg-[#16161A] flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-3">
          <div className="flex items-center gap-1.5" aria-hidden="true">
            <span className="w-2.5 h-2.5 rounded-full bg-zinc-300 dark:bg-zinc-700" />
            <span className="w-2.5 h-2.5 rounded-full bg-zinc-300 dark:bg-zinc-700" />
            <span className="w-2.5 h-2.5 rounded-full bg-zinc-300 dark:bg-zinc-700" />
          </div>
          <span className="font-mono text-xs font-semibold text-zinc-900 dark:text-zinc-100">
            Lingonberry-Router.dmg
          </span>
        </div>

        <div className="flex items-center gap-1 p-0.5 rounded-lg bg-zinc-200/70 dark:bg-zinc-900 border border-zinc-200 dark:border-zinc-800">
          {(
            [
              { id: 'dmg', label: 'DMG App' },
              { id: 'brew', label: 'Homebrew' },
              { id: 'source', label: 'From Source' },
            ] as const
          ).map((item) => (
            <button
              key={item.id}
              type="button"
              onClick={() => setMethod(item.id)}
              className={`px-2.5 py-1 rounded-md text-[11px] font-mono transition-colors whitespace-nowrap shrink-0 ${
                method === item.id
                  ? 'bg-white dark:bg-zinc-800 text-zinc-950 dark:text-white font-semibold'
                  : 'text-zinc-600 dark:text-zinc-400 hover:text-zinc-950 dark:hover:text-white'
              }`}
            >
              {item.label}
            </button>
          ))}
        </div>
      </div>

      <div
        className={`p-5 ${compact ? 'space-y-4' : 'grid grid-cols-1 lg:grid-cols-12 gap-6 items-center p-6'}`}
      >
        {/* Interactive Finder Drag-to-Applications Stage */}
        <div
          className={`${
            compact ? '' : 'lg:col-span-5'
          } rounded-xl border border-zinc-200 dark:border-zinc-800 bg-zinc-50 dark:bg-[#09090B] p-5 flex flex-col justify-between gap-4`}
        >
          <div className="flex items-center justify-between text-[11px] font-mono text-zinc-500 dark:text-zinc-400">
            <span>macOS 14+ · Apple Silicon &amp; Intel</span>
            <button
              type="button"
              onClick={() => setDragInstalled((prev) => !prev)}
              className="inline-flex items-center gap-1 text-indigo-600 dark:text-indigo-400 hover:underline font-medium"
            >
              {dragInstalled ? (
                <>
                  <RotateCcw className="w-3 h-3" />
                  <span>Reset Preview</span>
                </>
              ) : (
                <>
                  <Play className="w-3 h-3" />
                  <span>Simulate Drag</span>
                </>
              )}
            </button>
          </div>

          <div className="py-4 flex items-center justify-center gap-5 sm:gap-7 select-none">
            <div
              className={`flex flex-col items-center gap-2 text-center transition-transform duration-300 ease-out motion-reduce:transition-none ${
                dragInstalled ? 'translate-x-10 scale-90 opacity-60' : 'translate-x-0 scale-100 opacity-100'
              }`}
            >
              <div className="w-16 h-16 rounded-2xl bg-white dark:bg-[#141418] border border-zinc-200 dark:border-zinc-700 flex items-center justify-center shadow-xs">
                {!iconError ? (
                  <img
                    src="/assets/lingonberry-emblem.png"
                    alt="Lingonberry Router app icon"
                    referrerPolicy="no-referrer"
                    onError={() => setIconError(true)}
                    className="w-11 h-11 object-contain"
                  />
                ) : (
                  <Package className="w-7 h-7 text-indigo-600 dark:text-indigo-400" />
                )}
              </div>
              <span className="font-mono text-[11px] font-semibold text-zinc-900 dark:text-zinc-100 whitespace-nowrap">
                Lingonberry Router.app
              </span>
            </div>

            <div className="flex flex-col items-center gap-1 text-zinc-400 dark:text-zinc-500">
              <ArrowRight
                className={`w-5 h-5 transition-transform duration-300 motion-reduce:transition-none ${
                  dragInstalled ? 'translate-x-1 text-emerald-500' : ''
                }`}
              />
              <span className="font-mono text-[10px]">
                {dragInstalled ? 'copied' : 'drag'}
              </span>
            </div>

            <div
              className={`flex flex-col items-center gap-2 text-center transition-transform duration-300 motion-reduce:transition-none ${
                dragInstalled ? 'scale-105' : 'scale-100'
              }`}
            >
              <div
                className={`w-16 h-16 rounded-2xl border flex items-center justify-center transition-colors duration-200 ${
                  dragInstalled
                    ? 'bg-emerald-50 dark:bg-emerald-950/40 border-emerald-300 dark:border-emerald-700'
                    : 'bg-indigo-50/70 dark:bg-indigo-950/30 border-indigo-200 dark:border-indigo-900/60'
                }`}
              >
                {dragInstalled ? (
                  <Check className="w-7 h-7 text-emerald-600 dark:text-emerald-400" />
                ) : (
                  <Folder className="w-8 h-8 text-indigo-600 dark:text-indigo-400" />
                )}
              </div>
              <span className="font-mono text-[11px] font-medium text-zinc-700 dark:text-zinc-300 whitespace-nowrap">
                Applications
              </span>
            </div>
          </div>

          <div className="pt-3 border-t border-zinc-200 dark:border-zinc-800 text-[11px] font-mono text-zinc-500 dark:text-zinc-400 flex flex-wrap items-center justify-between gap-2">
            <span>
              {dragInstalled
                ? 'Installed to /Applications · ~/.lingonberry ready'
                : 'Bundles lingonberry + lingonberry-core'}
            </span>
            <span>Ad-hoc signed DMG</span>
          </div>
        </div>

        {/* Action & Command Details */}
        <div className={`${compact ? 'space-y-3' : 'lg:col-span-7 space-y-4'}`}>
          {method === 'dmg' && (
            <>
              <div className="space-y-1">
                <h3 className="text-base font-semibold text-zinc-950 dark:text-white">
                  Drag to Applications — zero self-config required
                </h3>
                <p className="text-xs text-zinc-600 dark:text-zinc-400 leading-relaxed">
                  First launch initializes <code className="font-mono">~/.lingonberry</code>,
                  generates a <code className="font-mono">0600</code> bearer token, and starts the
                  menu bar daemon. Since builds are ad-hoc signed without an Apple Developer ID, run
                  the quarantine clear command once after dragging.
                </p>
              </div>

              <div className="flex flex-wrap items-center gap-2.5">
                <a
                  href={DMG_DOWNLOAD_URL}
                  target="_blank"
                  rel="noreferrer"
                  onClick={() => onShowToast('Opening Lingonberry-Router.dmg release download')}
                  className="inline-flex items-center gap-2 px-4 py-2.5 rounded-lg bg-zinc-950 hover:bg-zinc-800 dark:bg-zinc-100 dark:hover:bg-white text-white dark:text-zinc-950 text-xs font-semibold transition-colors whitespace-nowrap shrink-0"
                >
                  <Download className="w-3.5 h-3.5" />
                  <span>Download Lingonberry-Router.dmg</span>
                </a>
                <a
                  href={RELEASES_URL}
                  target="_blank"
                  rel="noreferrer"
                  className="inline-flex items-center gap-1.5 px-3 py-2.5 rounded-lg border border-zinc-200 dark:border-zinc-700 bg-zinc-50 dark:bg-[#09090B] hover:bg-zinc-100 dark:hover:bg-zinc-900 text-xs font-mono text-zinc-700 dark:text-zinc-300 transition-colors whitespace-nowrap shrink-0"
                >
                  <span>Releases &amp; Checksums</span>
                  <ExternalLink className="w-3 h-3" />
                </a>
                <a
                  href={REPO_URL}
                  target="_blank"
                  rel="noreferrer"
                  className="text-xs font-mono text-zinc-500 dark:text-zinc-400 hover:text-zinc-950 dark:hover:text-white px-2 py-2 whitespace-nowrap shrink-0"
                >
                  brusnyak/lingonberry-router
                </a>
              </div>

              <div className="p-2.5 rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800 flex items-center justify-between gap-2 font-mono text-[11px]">
                <div className="flex items-center gap-2 truncate">
                  <ShieldCheck className="w-3.5 h-3.5 text-emerald-600 dark:text-emerald-400 shrink-0" />
                  <code className="text-zinc-700 dark:text-zinc-300 truncate">
                    {XATTR_CLEAR_COMMAND}
                  </code>
                </div>
                <button
                  type="button"
                  onClick={() =>
                    void copyCommand(
                      'xattr',
                      XATTR_CLEAR_COMMAND,
                      'Gatekeeper xattr clear command copied'
                    )
                  }
                  className="inline-flex items-center gap-1 px-2 py-1 rounded bg-white dark:bg-zinc-800 border border-zinc-200 dark:border-zinc-700 text-[11px] text-zinc-700 dark:text-zinc-200 shrink-0"
                >
                  {copiedKey === 'xattr' ? (
                    <Check className="w-3 h-3 text-emerald-600 dark:text-emerald-400" />
                  ) : (
                    <Copy className="w-3 h-3" />
                  )}
                  <span>Copy Fix</span>
                </button>
              </div>
            </>
          )}

          {method === 'brew' && (
            <>
              <div className="space-y-1">
                <h3 className="text-base font-semibold text-zinc-950 dark:text-white">
                  Install app + CLI aliases via Homebrew Cask (--no-quarantine)
                </h3>
                <p className="text-xs text-zinc-600 dark:text-zinc-400 leading-relaxed">
                  Installs <code className="font-mono">/Applications/Lingonberry Router.app</code>{' '}
                  and links both <code className="font-mono">lingonberry</code> and{' '}
                  <code className="font-mono">lingonberry-core</code> on PATH while skipping
                  macOS quarantine prompts for ad-hoc signed releases.
                </p>
              </div>
              <div className="p-3 rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800 flex items-center justify-between gap-2 font-mono text-xs">
                <code className="text-zinc-800 dark:text-zinc-200 truncate">{BREW_COMMAND}</code>
                <button
                  type="button"
                  onClick={() =>
                    void copyCommand('brew', BREW_COMMAND, 'Homebrew --no-quarantine command copied')
                  }
                  className="inline-flex items-center gap-1 px-2.5 py-1 rounded bg-white dark:bg-zinc-800 border border-zinc-200 dark:border-zinc-700 text-[11px] text-zinc-700 dark:text-zinc-200 shrink-0"
                >
                  {copiedKey === 'brew' ? <Check className="w-3 h-3" /> : <Copy className="w-3 h-3" />}
                  <span>Copy</span>
                </button>
              </div>
              <div className="text-[11px] font-mono text-zinc-500 dark:text-zinc-400">
                Clean removal later: <code>brew uninstall --cask --zap lingonberry-bar</code>
              </div>
            </>
          )}

          {method === 'source' && (
            <>
              <div className="space-y-1">
                <h3 className="text-base font-semibold text-zinc-950 dark:text-white">
                  Build &amp; package locally from source
                </h3>
                <p className="text-xs text-zinc-600 dark:text-zinc-400 leading-relaxed">
                  Runs <code className="font-mono">cargo test --locked</code>, compiles{' '}
                  <code className="font-mono">lingonberry-core</code> + SwiftUI bar, builds{' '}
                  <code className="font-mono">dist/Lingonberry-Router.dmg</code>, and links{' '}
                  <code className="font-mono">lingonberry</code> for terminal pre-flight checks.
                </p>
              </div>
              <div className="space-y-2">
                <div className="p-3 rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800 flex items-center justify-between gap-2 font-mono text-xs">
                  <div className="flex items-center gap-2 truncate">
                    <Terminal className="w-3.5 h-3.5 text-indigo-500 shrink-0" />
                    <code className="text-zinc-800 dark:text-zinc-200 truncate">
                      {LOCAL_DMG_COMMAND}
                    </code>
                  </div>
                  <button
                    type="button"
                    onClick={() =>
                      void copyCommand('local-dmg', LOCAL_DMG_COMMAND, 'Local DMG builder copied')
                    }
                    className="inline-flex items-center gap-1 px-2.5 py-1 rounded bg-white dark:bg-zinc-800 border border-zinc-200 dark:border-zinc-700 text-[11px] text-zinc-700 dark:text-zinc-200 shrink-0"
                  >
                    {copiedKey === 'local-dmg' ? (
                      <Check className="w-3 h-3" />
                    ) : (
                      <Copy className="w-3 h-3" />
                    )}
                    <span>Copy</span>
                  </button>
                </div>

                <div className="p-2.5 rounded-lg bg-zinc-50 dark:bg-[#09090B] border border-zinc-200 dark:border-zinc-800 flex items-center justify-between gap-2 font-mono text-[11px]">
                  <code className="text-zinc-700 dark:text-zinc-300 truncate">
                    {SOURCE_INSTALL_COMMAND}
                  </code>
                  <button
                    type="button"
                    onClick={() =>
                      void copyCommand(
                        'source',
                        SOURCE_INSTALL_COMMAND,
                        'Source install script copied'
                      )
                    }
                    className="inline-flex items-center gap-1 px-2 py-1 rounded bg-white dark:bg-zinc-800 border border-zinc-200 dark:border-zinc-700 text-[11px] text-zinc-700 dark:text-zinc-200 shrink-0"
                  >
                    {copiedKey === 'source' ? (
                      <Check className="w-3 h-3" />
                    ) : (
                      <Copy className="w-3 h-3" />
                    )}
                    <span>Copy CLI Install</span>
                  </button>
                </div>
              </div>
            </>
          )}
        </div>
      </div>
    </div>
  );
};
