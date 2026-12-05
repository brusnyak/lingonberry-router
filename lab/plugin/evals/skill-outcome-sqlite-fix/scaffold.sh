#!/usr/bin/env bash
set -euo pipefail
CASE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cp "${CASE_DIR}/fixture/store.py" ./store.py
cp "${CASE_DIR}/fixture/test_store.py" ./test_store.py
