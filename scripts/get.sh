#!/bin/bash
# One-command install or upgrade of Lingonberry Router from the latest GitHub release.
#   curl -fsSL https://github.com/brusnyak/lingonberry-router/releases/latest/download/get.sh | bash
#   ... | bash -s -- --wire     also add MCP tools + brief hook to Claude, Codex and OpenCode
# curl downloads are not quarantined; the checksum and bundle signature are verified instead.
set -euo pipefail

main() {
  local base="${LINGONBERRY_RELEASE_URL:-https://github.com/brusnyak/lingonberry-router/releases/latest/download}"
  local wire=0 work mount core
  local install_args=()
  while [[ $# -gt 0 ]]; do
    case "$1" in
      --wire) wire=1; shift ;;
      *) install_args+=("$1"); shift ;;
    esac
  done
  [[ "$(uname -s)" == Darwin ]] || { echo 'error: macOS is required' >&2; exit 1; }
  work="$(mktemp -d)"
  mount="$work/mount"
  mkdir "$mount"
  echo "Downloading from $base"
  curl -fsSL -o "$work/Lingonberry-Router.dmg" "$base/Lingonberry-Router.dmg"
  curl -fsSL -o "$work/SHA256SUMS.txt" "$base/SHA256SUMS.txt"
  (cd "$work" && shasum -a 256 -c SHA256SUMS.txt)
  hdiutil attach -nobrowse -readonly -mountpoint "$mount" "$work/Lingonberry-Router.dmg" >/dev/null
  trap "hdiutil detach '$mount' >/dev/null 2>&1 || true" EXIT
  core="$mount/Lingonberry Router.app/Contents/MacOS/lingonberry-core"
  [[ "$(cat "$mount/Lingonberry Router.app/Contents/Resources/build-info.json")" == *"\"architecture\":\"$(uname -m)\""* ]] \
    || { echo "error: this release is not built for $(uname -m)" >&2; exit 1; }
  [[ -x "$core" ]] || { echo 'error: incomplete download' >&2; exit 1; }
  /bin/bash "$mount/Lingonberry Router.app/Contents/Resources/install_app.sh" ${install_args[@]+"${install_args[@]}"}
  if [[ "$wire" -eq 1 ]]; then
    "/Applications/Lingonberry Router.app/Contents/MacOS/lingonberry-core" self-config --apply >/dev/null
    echo 'Agent wiring applied (undo: lingonberry-core self-config --remove). Restart agent sessions.'
  fi
}

# Wrapped in main so a truncated download cannot run half a script.
main "$@"
