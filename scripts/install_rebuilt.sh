#!/bin/bash
# Build the current source into a staging dir, then install it with install_app.sh
# (verify, backup of the previous app, atomic swap, health check, rollback).
# Started detached by the menu bar "Update" button, because the install restarts the tray itself.
set -euo pipefail

ROOT_DIR="${LINGONBERRY_SOURCE:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}"
LOG="$HOME/Library/Logs/Lingonberry-install.log"
mkdir -p "$(dirname "$LOG")"
exec >>"$LOG" 2>&1
echo "=== install rebuilt $(date '+%Y-%m-%d %H:%M:%S') source=$ROOT_DIR"

STAGE="$(mktemp -d "${TMPDIR:-/tmp}/lingonberry-stage.XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT

"$ROOT_DIR/scripts/build_mac_app.sh" --stage-only "$STAGE"
"$ROOT_DIR/scripts/install_app.sh" --app "$STAGE/Lingonberry Router.app"
echo "=== install finished ok"
