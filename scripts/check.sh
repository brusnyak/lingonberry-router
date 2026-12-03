#!/usr/bin/env bash
# Run before every push. Covers Rust core tests, SwiftUI XCTest + release build, selection evals, Web Vitest/lint/build, and gitleaks.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

python3 scripts/test_install_app.py -v

cargo test --locked --manifest-path core/Cargo.toml
cargo build --locked --manifest-path core/Cargo.toml
swift test --package-path ui/macos-swift
swift build -c release --package-path ui/macos-swift
python3 evals/fts_eval.py
npm test
npm run lint
npm run build
if command -v gitleaks >/dev/null 2>&1; then
  gitleaks detect --source . --redact --no-banner
fi
echo "check.sh: all passed"
