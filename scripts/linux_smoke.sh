#!/bin/bash
# Prove the core builds and selects on a raw Linux box, with no macOS, Keychain or owner skills.
# Run on any Linux host with Rust + python3, or on a Mac with Docker:  ./scripts/linux_smoke.sh --docker
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

usage() {
  cat <<EOF
Usage: $0 [--docker] [--help]

Prove the core builds and selects on a raw Linux box, with no macOS, Keychain or owner skills.

Options:
  --docker  Run the smoke test inside a Docker container (rust:1-bookworm) instead of the host.
  --help    Show this usage message and exit 0 without running anything.

EOF
}

if [[ "${1:-}" == "--help" || "${1:-}" == "-h" ]]; then
  usage
  exit 0
fi

if [[ "${1:-}" == "--docker" ]]; then
  command -v docker >/dev/null || { echo "error: docker not found (macOS: colima start)" >&2; exit 1; }
  exec docker run --rm -v "$ROOT:/src:ro" -w /src -e CARGO_TARGET_DIR=/tmp/target rust:1-bookworm \
    bash -c 'cp -r /src /work && cd /work && ./scripts/linux_smoke.sh'
fi

cd "$ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/core/target}"
step() { printf '  \033[38;5;161m●\033[0m %s\n' "$1"; }

step "Build core"
cargo build --locked -q --manifest-path core/Cargo.toml
BIN="$CARGO_TARGET_DIR/debug/lingonberry-core"
export LINGONBERRY_CORE_BIN="$BIN"

step "Unit and integration tests"
out="$(cargo test --locked -q --manifest-path core/Cargo.toml 2>&1)" || { echo "$out" | tail -30 >&2; exit 1; }
echo "$out" | grep -E "^test result" | awk '{p+=$4; f+=$6} END {printf "    %d passed, %d failed\n", p, f}'

step "Selection eval on fixture catalog"
python3 evals/fts_eval.py | tail -4

step "Delegation gate (generic spawn, enforce mode)"
export LINGONBERRY_HOME="$(mktemp -d "${TMPDIR:-/tmp}/lb-smoke.XXXXXX")"
"$BIN" init --yes >/dev/null 2>&1 || true
python3 - <<'PY'
import json, os
p = os.path.join(os.environ["LINGONBERRY_HOME"], "config.json")
c = json.load(open(p)) if os.path.exists(p) else {}
c["delegation_mode"] = "enforce"
json.dump(c, open(p, "w"))
PY
J='{"tool_name":"Agent","tool_input":{"subagent_type":"general-purpose","prompt":"find and fix the flaky sqlite test"}}'
first="$(echo "$J" | "$BIN" delegate-gate)"; retry="$(echo "$J" | "$BIN" delegate-gate)"
[[ "$first" == *'"deny"'* ]] || { echo "FAIL: first generic spawn not denied: $first" >&2; exit 1; }
[[ "$retry" != *'"deny"'* ]] || { echo "FAIL: identical retry still denied" >&2; exit 1; }
echo "    first spawn denied, identical retry allowed"
echo "linux_smoke: passed"
