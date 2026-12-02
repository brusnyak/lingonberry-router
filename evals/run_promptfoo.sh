#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
python3 fts_eval.py
if command -v npx >/dev/null 2>&1; then
  PROMPTFOO_DISABLE_TELEMETRY=1 npx --yes promptfoo eval --config promptfooconfig.yaml --no-cache
fi
