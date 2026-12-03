#!/bin/bash
set -euo pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
APP=""
DMG=0
LAUNCH=1
APPLY_SELF_CONFIG=0
while [[ $# -gt 0 ]]; do
  case "$1" in
    --app) APP="$2"; shift 2 ;;
    --install) shift ;;
    --dmg) DMG=1; shift ;;
    --no-launch) LAUNCH=0; shift ;;
    --apply-self-config) APPLY_SELF_CONFIG=1; shift ;;
    -h|--help)
      echo 'Usage: install_mac.sh [--app PATH.app] [--dmg] [--no-launch] [--apply-self-config]'
      echo 'No --app: test and build this checkout before replacing the installed version.'
      exit 0 ;;
    *) echo "error: unknown option $1" >&2; exit 1 ;;
  esac
done
[[ "$(uname -s)" == Darwin ]] || { echo 'error: macOS is required' >&2; exit 1; }
if [[ -z "$APP" ]]; then
  cargo test --locked --manifest-path "$ROOT_DIR/core/Cargo.toml"
  swift test --jobs "${SWIFT_BUILD_JOBS:-2}" --package-path "$ROOT_DIR/ui/macos-swift"
  FLAGS=()
  if [[ "$DMG" -eq 1 ]]; then FLAGS+=(--dmg); fi
  /bin/bash "$ROOT_DIR/scripts/build_mac_app.sh" ${FLAGS[@]+"${FLAGS[@]}"}
  APP="$ROOT_DIR/dist/Lingonberry Router.app"
fi
FLAGS=(--app "$APP")
if [[ "$LAUNCH" -eq 0 ]]; then FLAGS+=(--no-launch); fi
/bin/bash "$ROOT_DIR/scripts/install_app.sh" ${FLAGS[@]+"${FLAGS[@]}"}
if [[ "$APPLY_SELF_CONFIG" -eq 1 ]]; then
  "/Applications/Lingonberry Router.app/Contents/MacOS/lingonberry-core" self-config --apply
fi
