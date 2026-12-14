#!/bin/bash
# Install an already-built bundle. Also shipped inside Contents/Resources.
set -euo pipefail

APP_NAME="Lingonberry Router.app"
SOURCE="$(cd "$(dirname "$0")/.." && pwd)/dist/$APP_NAME"
if [[ "$(basename "$(dirname "$0")")" == Resources ]]; then
  SOURCE="$(cd "$(dirname "$0")/../.." && pwd)"
fi
APPLICATIONS=/Applications
BACKUPS="$HOME/Library/Application Support/Lingonberry Router/backups"
ROUTER_STATE="${LINGONBERRY_HOME:-$HOME/.lingonberry}"
LAUNCH=1
BIN_DIR="$HOME/.local/bin"
CUSTOM_BIN=0
while [[ $# -gt 0 ]]; do
  case "$1" in
    --app) SOURCE="$2"; shift 2 ;;
    --applications-dir) APPLICATIONS="$2"; shift 2 ;;
    --backup-dir) BACKUPS="$2"; shift 2 ;;
    --bin-dir) BIN_DIR="$2"; CUSTOM_BIN=1; shift 2 ;;
    --no-launch) LAUNCH=0; shift ;;
    -h|--help)
      echo 'Usage: install_app.sh [--app PATH.app] [--no-launch]'
      echo 'Replaces the app and CLI links; preserves ~/.lingonberry and Keychain.'
      exit 0 ;;
    *) echo "error: unknown option $1" >&2; exit 1 ;;
  esac
done

fail() { echo "error: $*" >&2; exit 1; }
[[ "$(uname -s)" == Darwin ]] || fail 'macOS is required'
[[ -d "$SOURCE" ]] || fail "bundle not found: $SOURCE"
SOURCE="$(cd "$SOURCE" && pwd -P)"
CORE="$SOURCE/Contents/MacOS/lingonberry-core"
[[ -x "$CORE" && -x "$SOURCE/Contents/MacOS/lingonberry-tray" ]] || fail 'incomplete app bundle'
codesign --verify --deep --strict "$SOURCE"
[[ "$("$CORE" --version)" == 'lingonberry-core '* ]] || fail 'unexpected core executable'
mkdir -p "$APPLICATIONS" "$BACKUPS"
APPLICATIONS="$(cd "$APPLICATIONS" && pwd -P)"
DEST="$APPLICATIONS/$APP_NAME"
[[ "$SOURCE" != "$DEST" ]] || fail 'run the installer from the downloaded/staged app, not the installed app'
BACKUP="$(mktemp -d "$BACKUPS/upgrade-$(date +%Y%m%d-%H%M%S)-XXXXXX")"
chmod 700 "$BACKUP"
STAGE="$(mktemp -d "$APPLICATIONS/.lingonberry-stage-XXXXXX")/$APP_NAME"
ditto "$SOURCE" "$STAGE"
codesign --verify --deep --strict "$STAGE"

# Refuse to replace an unrelated command, even when it occupies a legacy path.
LINKS=("$BIN_DIR/lingonberry-core" "$BIN_DIR/lingonberry")
LEGACY_DIRS=()
if [[ "$CUSTOM_BIN" -eq 0 ]]; then LEGACY_DIRS=("$HOME/.cargo/bin" /usr/local/bin /opt/homebrew/bin); fi
for dir in ${LEGACY_DIRS[@]+"${LEGACY_DIRS[@]}"}; do
  for name in lingonberry-core lingonberry; do
    path="$dir/$name"
    if [[ -e "$path" || -L "$path" ]]; then LINKS+=("$path"); fi
  done
done
for path in "${LINKS[@]}"; do
  if [[ -e "$path" || -L "$path" ]]; then
    [[ -w "$(dirname "$path")" ]] || fail "not writable: $path"
    if [[ -L "$path" && "$(readlink "$path")" == *'Lingonberry Router.app/Contents/MacOS/lingonberry'* ]]; then
      continue
    fi
    [[ -x "$path" && "$("$path" --version 2>/dev/null)" == 'lingonberry-core '* ]] || fail "unrecognized legacy command: $path"
  fi
done

# Identify the listener before stopping anything; never kill by a broad name match.
PID="$(lsof -nP -t -iTCP:8799 -sTCP:LISTEN 2>/dev/null || true)"
if [[ -n "$PID" ]]; then
  [[ "$PID" != *$'\n'* ]] || fail 'multiple listeners on port 8799'
  EXE="$(lsof -a -p "$PID" -d txt -Fn 2>/dev/null | sed -n 's/^n//p' | head -1)"
  case "$EXE" in
    "$DEST/Contents/MacOS/lingonberry-core") ;;
    *)
      if [[ "$LAUNCH" -eq 0 && "$CUSTOM_BIN" -eq 1 && "$APPLICATIONS" != /Applications ]]; then
        # An offline install with its own bundle and CLI paths has no claim on the live listener.
        PID=""
      else
        case "$EXE" in
          "$HOME/.cargo/bin/lingonberry-core"|"$HOME/.local/bin/lingonberry-core"|/usr/local/bin/lingonberry-core|/opt/homebrew/bin/lingonberry-core) ;;
          *) fail "port 8799 belongs to another executable: $EXE" ;;
        esac
      fi ;;
  esac
fi

# kill -0 also succeeds on a zombie (exited, not yet reaped by its parent).
alive() {
  local state
  state="$(ps -o stat= -p "$1" 2>/dev/null || true)"
  [[ -n "$state" && "$state" != *Z* ]]
}

# Inspect the executable before terminating a menu bar process. No AppleScript
# lookup: a fresh install has no registered app id, and must still succeed.
stop_ui() {
  for ui_pid in $(pgrep -u "$(id -u)" -x lingonberry-tray 2>/dev/null || true); do
    ui_exe="$(lsof -a -p "$ui_pid" -d txt -Fn 2>/dev/null | sed -n 's/^n//p' | head -1)"
    if [[ "$ui_exe" == "$DEST/Contents/MacOS/lingonberry-tray" ]]; then
      kill -TERM "$ui_pid" 2>/dev/null || true
      for _ in {1..50}; do
        if ! alive "$ui_pid"; then break; fi
        sleep 0.1
      done
      if alive "$ui_pid"; then return 1; fi
    fi
  done
}

APP_MOVED=0
NEW_APP=0
LINK_COUNT=0
rollback() {
  status=$?
  trap - EXIT
  if [[ "$status" -ne 0 ]]; then
    echo "Installation failed; restoring previous app and CLI links from $BACKUP" >&2
    if [[ "$NEW_APP" -eq 1 && "$LAUNCH" -eq 1 ]]; then
      stop_ui || true
      new_pid="$(lsof -nP -t -iTCP:8799 -sTCP:LISTEN 2>/dev/null || true)"
      if [[ -n "$new_pid" && "$new_pid" != *$'\n'* ]]; then
        new_exe="$(lsof -a -p "$new_pid" -d txt -Fn 2>/dev/null | sed -n 's/^n//p' | head -1)"
        if [[ "$new_exe" == "$DEST/Contents/MacOS/lingonberry-core" ]]; then kill -TERM "$new_pid" 2>/dev/null || true; fi
      fi
    fi
    if [[ "$NEW_APP" -eq 1 && -d "$DEST" ]]; then mv "$DEST" "$BACKUP/failed.app"; fi
    if [[ "$APP_MOVED" -eq 1 ]]; then mv "$BACKUP/previous.app" "$DEST"; fi
    i=0
    while [[ "$i" -lt "$LINK_COUNT" ]]; do
      path="${LINKS[$i]}"
      if [[ -L "$path" ]]; then mv "$path" "$BACKUP/failed-link-$i"; fi
      if [[ -e "$BACKUP/link-$i" || -L "$BACKUP/link-$i" ]]; then mv "$BACKUP/link-$i" "$path"; fi
      i=$((i + 1))
    done
    if [[ -n "$PID" && "$APP_MOVED" -eq 1 && "$LAUNCH" -eq 1 ]]; then open "$DEST" || true; fi
  fi
  exit "$status"
}
trap rollback EXIT

# Quit only our menu bar UI. It otherwise retains the old version in memory.
stop_ui || fail 'menu bar app did not stop; installation cancelled'
if [[ -n "$PID" ]]; then
  kill -TERM "$PID" 2>/dev/null || true
  for _ in {1..50}; do
    if ! alive "$PID"; then break; fi
    sleep 0.1
  done
  if alive "$PID"; then fail 'daemon did not stop; installation cancelled'; fi
fi

# SQLite's online backup includes committed WAL data; copying the .db alone does not.
if [[ -f "$ROUTER_STATE/router.db" ]]; then
  backup_db="${BACKUP//\'/\'\'}/router.db"
  sqlite3 "$ROUTER_STATE/router.db" "VACUUM INTO '$backup_db';"
  chmod 600 "$BACKUP/router.db"
fi
for name in config.json api.token; do
  if [[ -f "$ROUTER_STATE/$name" ]]; then
    cp -p "$ROUTER_STATE/$name" "$BACKUP/$name"
    chmod 600 "$BACKUP/$name"
  fi
done

if [[ -d "$DEST" ]]; then mv "$DEST" "$BACKUP/previous.app"; APP_MOVED=1; fi
mv "$STAGE" "$DEST"
NEW_APP=1
BUNDLED_CORE="$DEST/Contents/MacOS/lingonberry-core"
i=0
for path in "${LINKS[@]}"; do
  mkdir -p "$(dirname "$path")"
  printf '%s\n' "$path" >> "$BACKUP/link-paths.txt"
  if [[ -e "$path" || -L "$path" ]]; then mv "$path" "$BACKUP/link-$i"; fi
  LINK_COUNT=$((i + 1))
  ln -s "$BUNDLED_CORE" "$path"
  i=$((i + 1))
done
"$BUNDLED_CORE" --version
if [[ "$LAUNCH" -eq 1 ]]; then
  open "$DEST"
  HEALTHY=0
  for _ in {1..50}; do
    if curl --fail --silent --max-time 1 http://127.0.0.1:8799/health >/dev/null; then HEALTHY=1; break; fi
    sleep 0.2
  done
  [[ "$HEALTHY" -eq 1 ]] || fail 'new daemon did not become healthy'
  new_pid="$(lsof -nP -t -iTCP:8799 -sTCP:LISTEN 2>/dev/null || true)"
  [[ -n "$new_pid" && "$new_pid" != *$'\n'* ]] || fail 'cannot identify the new daemon'
  new_exe="$(lsof -a -p "$new_pid" -d txt -Fn 2>/dev/null | sed -n 's/^n//p' | head -1)"
  [[ "$new_exe" == "$BUNDLED_CORE" ]] || fail "healthy listener uses another core: $new_exe"
  token_file="$ROUTER_STATE/api.token"
  [[ -r "$token_file" ]] || fail 'installed daemon has no readable MCP token'
  mcp_token="$(tr -d '\r\n' < "$token_file")"
  [[ -n "$mcp_token" ]] || fail 'installed daemon has an empty MCP token'
  if ! tools="$(printf 'Authorization: Bearer %s\n' "$mcp_token" |
    curl --fail --silent --max-time 3 --noproxy '*' --header @- \
      --header 'Content-Type: application/json' \
      --data '{"jsonrpc":"2.0","id":1,"method":"tools/list"}' \
      http://127.0.0.1:8799/api/mcp)"; then
    fail 'installed daemon failed the authenticated MCP check'
  fi
  for tool in lb_brief lb_skill lb_run lb_fanout lb_status; do
    [[ "$tools" == *"\"$tool\""* ]] || fail "installed daemon is missing MCP tool $tool"
  done
fi
trap - EXIT
printf '  \033[38;5;161m●\033[0m Installed %s\n' "$DEST"
printf '    backup   %s\n    kept     settings, database, token, Keychain\n    next     restart agent MCP sessions, then: lingonberry-core doctor\n' "$BACKUP"
