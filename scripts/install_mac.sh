#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"

APPLY_SELF_CONFIG=0
CREATE_DMG=0

for arg in "$@"; do
  case "$arg" in
    --install) ;; # default behavior installs /Applications/Lingonberry Router.app
    --dmg) CREATE_DMG=1 ;;
    --apply-self-config) APPLY_SELF_CONFIG=1 ;;
    *)
      echo "error: unknown option '$arg'" >&2
      exit 1
      ;;
  esac
done

echo "==> Lingonberry Router · Standalone macOS Installer"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "error: scripts/install_mac.sh is for macOS (Darwin)." >&2
  exit 1
fi

for cmd in swift cargo rustc git; do
  if ! command -v "$cmd" >/dev/null 2>&1; then
    echo "error: missing '$cmd'. Install Xcode Command Line Tools (xcode-select --install) and Rust (https://rustup.rs) first." >&2
    exit 1
  fi
done

echo "==> 1/4 Running Rust core tests & release build..."
(
  cd "$ROOT_DIR/core"
  cargo test --locked
  cargo build --release --locked
)

echo "==> 2/4 Building & installing /Applications/Lingonberry Router.app..."
BUILD_FLAGS=("--install" "--skip-core")
if [[ "$CREATE_DMG" -eq 1 ]]; then
  BUILD_FLAGS+=("--dmg")
fi
"$ROOT_DIR/scripts/build_mac_app.sh" "${BUILD_FLAGS[@]}"

BUNDLED_CORE="/Applications/Lingonberry Router.app/Contents/MacOS/lingonberry-core"
if [[ ! -x "$BUNDLED_CORE" ]]; then
  echo "error: bundled lingonberry-core missing at $BUNDLED_CORE" >&2
  exit 1
fi

echo "==> 3/4 Initializing ~/.lingonberry (first-run config, mini-harness, api.token)..."
"$BUNDLED_CORE" init --yes

if [[ "$APPLY_SELF_CONFIG" -eq 1 ]]; then
  echo "==> Applying MCP + optional UserPromptSubmit hook wiring..."
  "$BUNDLED_CORE" self-config --apply
fi

if [[ -w /usr/local/bin ]]; then
  ln -sf "$BUNDLED_CORE" /usr/local/bin/lingonberry-core
  ln -sf "$BUNDLED_CORE" /usr/local/bin/lingonberry
  echo "Linked /usr/local/bin/lingonberry and lingonberry-core"
elif [[ -d "$HOME/.local/bin" && -w "$HOME/.local/bin" ]]; then
  ln -sf "$BUNDLED_CORE" "$HOME/.local/bin/lingonberry-core"
  ln -sf "$BUNDLED_CORE" "$HOME/.local/bin/lingonberry"
  echo "Linked $HOME/.local/bin/lingonberry and lingonberry-core"
fi

echo "==> 4/4 Launching Lingonberry Router.app..."
open "/Applications/Lingonberry Router.app"

echo ""
echo "Installed /Applications/Lingonberry Router.app."
echo "Run pre-flight context audit in any repo: lingonberry check ."
echo "Add keys or configure agent MCP/hook wiring anytime from the menu bar -> Setup."
