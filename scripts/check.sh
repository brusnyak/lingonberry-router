#!/usr/bin/env bash
# Run before every push. Covers Rust core tests, SwiftUI XCTest + release build, selection evals, Web Vitest/lint/build, and gitleaks.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

python3 scripts/test_install_app.py -v
python3 -m unittest discover -s evals -p 'test_real_catalog_eval.py'

cargo test --locked --manifest-path core/Cargo.toml
cargo build --locked --manifest-path core/Cargo.toml
if command -v swift >/dev/null 2>&1; then
  swift test --package-path ui/macos-swift
  swift build -c release --package-path ui/macos-swift
else
  echo "check.sh: swift not installed; skipping SwiftUI test and release build"
fi
python3 evals/fts_eval.py
npm test
npm run lint
npm run build
if command -v gitleaks >/dev/null 2>&1; then
  gitleaks detect --source . --redact --no-banner
fi
echo "check.sh: all passed"

# DOCUMENTATION SYNC REMINDER (manual gate — not automatable)
# If this change alters behavior described in docs/STUDIO-NEXT.md, ARCHITECTURE_STATE.md,
# WORKFLOW.md, or AGENTS.md, update those docs in the same turn before calling it done.
echo "check.sh: remember doc sync — did any behavior change need a docs update?"
