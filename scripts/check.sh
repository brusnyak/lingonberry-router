#!/usr/bin/env bash
# Run before every push. Covers Rust core tests, SwiftUI XCTest + release build, Web Vitest/lint/build, and gitleaks.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

cargo test --locked --manifest-path core/Cargo.toml
cargo build --locked --manifest-path core/Cargo.toml
swift test --package-path ui/macos-swift
swift build -c release --package-path ui/macos-swift
npm test
npm run lint
npm run build
gitleaks detect --source . --redact --no-banner
echo "check.sh: all passed"
