#!/bin/bash
# Build the drag-to-install DMG with dmgbuild (declarative, headless; settings in packaging/dmg-settings.py).
# Usage: make_dmg.sh "Lingonberry Router.app" out.dmg
set -euo pipefail
APP="$1"; OUT="$2"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VENV="${LINGONBERRY_DMG_VENV:-$HERE/dist/.venv-dmg}"
if [[ ! -x "$VENV/bin/dmgbuild" ]]; then
  python3 -m venv "$VENV"
  "$VENV/bin/pip" install --quiet dmgbuild
fi
"$VENV/bin/dmgbuild" -s "$HERE/packaging/dmg-settings.py" -D "app=$APP" "Lingonberry Router" "$OUT"
