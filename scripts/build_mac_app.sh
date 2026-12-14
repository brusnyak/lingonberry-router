#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CORE_DIR="$ROOT_DIR/core"
SWIFT_DIR="$ROOT_DIR/ui/macos-swift"
APP_NAME="Lingonberry Router.app"
DMG_PATH="$ROOT_DIR/dist/Lingonberry-Router.dmg"
ICON_SRC="$SWIFT_DIR/Sources/LingonberryBar/Resources/appicon_1024.png"

INSTALL=0
CREATE_DMG=0
SKIP_CORE=0
STAGE_ONLY=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --install) INSTALL=1 ;;
    --dmg) CREATE_DMG=1 ;;
    --skip-core) SKIP_CORE=1 ;;
    --stage-only) STAGE_ONLY="$2"; shift ;;
    -h|--help)
      cat <<'EOF'
Usage: ./scripts/build_mac_app.sh [--install] [--dmg] [--skip-core] [--stage-only DIR]
  --install       Copy Lingonberry Router.app into /Applications
  --dmg           Create drag-and-drop installer dist/Lingonberry-Router.dmg
  --skip-core     Reuse only core/target/release/lingonberry-core
  --stage-only    Build .app into DIR without installing
EOF
      exit 0
      ;;
    *)
      echo "error: unknown flag '$1'" >&2
      exit 1
      ;;
  esac
  shift
done

if [[ -n "$STAGE_ONLY" ]]; then
  INSTALL=0
  CREATE_DMG=0
fi

if [[ -n "$STAGE_ONLY" ]]; then
  APP_DIR="$(cd "$STAGE_ONLY" && pwd)/$APP_NAME"
else
  APP_DIR="$ROOT_DIR/dist/$APP_NAME"
fi

# Output policy: one line per step; full tool output only on failure or with VERBOSE=1.
step() { printf '  \033[38;5;161m●\033[0m %s\n' "$1"; }
quiet() {
  if [[ "${VERBOSE:-0}" == "1" ]]; then "$@"; return; fi
  local log; log="$(mktemp)"
  if ! "$@" >"$log" 2>&1; then cat "$log" >&2; echo "error: step failed (log above)" >&2; return 1; fi
  rm -f "$log"
}

export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"

if [[ "$SKIP_CORE" -eq 0 ]]; then
  if command -v cargo >/dev/null 2>&1; then
    step "Building core (release)"
    quiet cargo build --release --locked --manifest-path "$CORE_DIR/Cargo.toml"
  else
    echo "warn: cargo not found; attempting to bundle prebuilt lingonberry-core..." >&2
  fi
fi

CORE_BIN="$CORE_DIR/target/release/lingonberry-core"
if [[ ! -x "$CORE_BIN" ]]; then
  echo "error: missing $CORE_BIN; build this checkout first" >&2
  exit 1
fi

step "Building menu bar app"
(
  cd "$SWIFT_DIR"
  quiet swift build -c release --jobs "${SWIFT_BUILD_JOBS:-2}"
)

TRAY_BIN="$(cd "$SWIFT_DIR" && swift build -c release --jobs "${SWIFT_BUILD_JOBS:-2}" --show-bin-path)/lingonberry-tray"
if [[ ! -x "$TRAY_BIN" ]]; then
  echo "error: lingonberry-tray binary not found at $TRAY_BIN" >&2
  exit 1
fi

if [[ -e "$APP_DIR" ]]; then
  mv "$APP_DIR" "$ROOT_DIR/dist/previous-app-$(date +%Y%m%d-%H%M%S)-$$"
fi
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

cp "$TRAY_BIN" "$APP_DIR/Contents/MacOS/lingonberry-tray"
cp "$CORE_BIN" "$APP_DIR/Contents/MacOS/lingonberry-core"
chmod +x "$APP_DIR/Contents/MacOS/lingonberry-tray" "$APP_DIR/Contents/MacOS/lingonberry-core"
ln -sf lingonberry-core "$APP_DIR/Contents/MacOS/lingonberry"
cp "$SWIFT_DIR/Sources/LingonberryBar/Info.plist" "$APP_DIR/Contents/Info.plist"
cp "$ROOT_DIR/scripts/install_app.sh" "$APP_DIR/Contents/Resources/install_app.sh"
VERSION="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$CORE_DIR/Cargo.toml" | head -1)"
REVISION="$(git -C "$ROOT_DIR" rev-parse HEAD 2>/dev/null || echo "dev")"
BUILD="$(git -C "$ROOT_DIR" rev-list --count HEAD 2>/dev/null || echo "1")"
SOURCE_STATUS="$(git -C "$ROOT_DIR" status --porcelain --untracked-files=normal 2>/dev/null || echo unknown)"
DIRTY=false
if [[ -n "$SOURCE_STATUS" ]]; then DIRTY=true; fi
/usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $VERSION" "$APP_DIR/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleVersion $BUILD" "$APP_DIR/Contents/Info.plist"
printf '{"version":"%s","revision":"%s","architecture":"%s","dirty":%s}\n' \
  "$VERSION" "$REVISION" "$(uname -m)" "$DIRTY" > "$APP_DIR/Contents/Resources/build-info.json"

if [[ -f "$ICON_SRC" ]] && command -v sips >/dev/null 2>&1 && command -v iconutil >/dev/null 2>&1; then
  ICONSET_PARENT="$(mktemp -d)"
  ICONSET_DIR="$ICONSET_PARENT/icon.iconset"
  mkdir -p "$ICONSET_DIR"
  sips -z 16 16     "$ICON_SRC" --out "$ICONSET_DIR/icon_16x16.png"      >/dev/null
  sips -z 32 32     "$ICON_SRC" --out "$ICONSET_DIR/icon_16x16@2x.png"   >/dev/null
  sips -z 32 32     "$ICON_SRC" --out "$ICONSET_DIR/icon_32x32.png"      >/dev/null
  sips -z 64 64     "$ICON_SRC" --out "$ICONSET_DIR/icon_32x32@2x.png"   >/dev/null
  sips -z 128 128   "$ICON_SRC" --out "$ICONSET_DIR/icon_128x128.png"    >/dev/null
  sips -z 256 256   "$ICON_SRC" --out "$ICONSET_DIR/icon_128x128@2x.png" >/dev/null
  sips -z 256 256   "$ICON_SRC" --out "$ICONSET_DIR/icon_256x256.png"    >/dev/null
  sips -z 512 512   "$ICON_SRC" --out "$ICONSET_DIR/icon_256x256@2x.png" >/dev/null
  sips -z 512 512   "$ICON_SRC" --out "$ICONSET_DIR/icon_512x512.png"    >/dev/null
  sips -z 1024 1024 "$ICON_SRC" --out "$ICONSET_DIR/icon_512x512@2x.png" >/dev/null
  iconutil -c icns "$ICONSET_DIR" -o "$APP_DIR/Contents/Resources/icon.icns"
  mkdir -p "$ROOT_DIR/dist" && mv "$ICONSET_PARENT" "$ROOT_DIR/dist/icon-build-$$"
fi

if command -v codesign >/dev/null 2>&1; then
  BUNDLE_ID="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$APP_DIR/Contents/Info.plist")"
  SIGN_ID="${LINGONBERRY_SIGN_IDENTITY:-${CODESIGN_IDENTITY:-}}"
  if [[ -z "$SIGN_ID" ]]; then
    IDS="$(security find-identity -v -p codesigning 2>/dev/null || true)"
    SIGN_ID="$(printf '%s\n' "$IDS" | sed -n 's/.*"\(Developer ID Application:[^"]*\)".*/\1/p' | head -1)"
    [[ -n "$SIGN_ID" ]] || SIGN_ID="$(printf '%s\n' "$IDS" | sed -n 's/.*"\(Lingonberry Local Signing\)".*/\1/p' | head -1)"
  fi
  step "Signing"
  if [[ -n "$SIGN_ID" ]]; then
    echo "Signing with stable identity: $SIGN_ID (bundle id $BUNDLE_ID)"
    quiet codesign --force --deep --identifier "$BUNDLE_ID" --sign "$SIGN_ID" "$APP_DIR"
  else
    echo "WARNING: no stable signing identity found; falling back to ad-hoc." >&2
    echo "WARNING: macOS privacy (TCC) grants will RESET on every reinstall. See docs/macos-signing.md." >&2
    quiet codesign --force --deep --identifier "$BUNDLE_ID" --sign - "$APP_DIR"
  fi
  codesign --verify --deep --strict "$APP_DIR"
fi

if [[ "$INSTALL" -eq 1 ]]; then
  /bin/bash "$ROOT_DIR/scripts/install_app.sh" --app "$APP_DIR"
fi

if [[ "$CREATE_DMG" -eq 1 ]]; then
  if ! command -v hdiutil >/dev/null 2>&1; then
    echo "error: hdiutil is required on macOS to package .dmg" >&2
    exit 1
  fi
  step "Packaging installer"
  if [[ -e "$DMG_PATH" ]]; then mv "$DMG_PATH" "$DMG_PATH.previous-$$"; fi
  quiet /bin/bash "$ROOT_DIR/scripts/make_dmg.sh" "$APP_DIR" "$DMG_PATH"
fi

printf "\n  Built %s\n" "$APP_DIR"
if [[ "$CREATE_DMG" -eq 1 ]]; then printf "  Installer %s\n" "$DMG_PATH"; fi
