# Shared helpers for dev/up.sh, dev/down.sh, dev/status.sh and dev/smoke.sh.
# Sourced, not run. Bash 3.2 compatible (the macOS /bin/bash).
#
# Settings come from ./.env only. They are read into shell variables (never
# exported) and each process gets an explicit list through `env -i`, so no
# setting leaks into a process that must not hold it (a hybrid metastore
# never sees a storage key). Values are never printed; only names are.

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
RUN_DIR="$ROOT/.local/run"
LOG_DIR="$ROOT/.local/logs"
COMPOSE=(docker compose -f "$ROOT/dev/compose.yaml" --env-file "$ROOT/.env")
# Debug builds, like the e2e harness; the worker is always release (see build()).
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target/b}"
BIN_DIR="$CARGO_TARGET_DIR/debug"
WORKER_BIN="$CARGO_TARGET_DIR/release/lake-worker"

say() { printf '%s\n' "$*"; }
step() { printf '\n== %s\n' "$*"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

# Reads KEY=VALUE lines of ./.env into shell variables without executing
# anything; comments and malformed keys are skipped.
load_env() {
  [ -f "$ROOT/.env" ] || return 0
  local key value
  while IFS= read -r line || [ -n "$line" ]; do
    case "$line" in '#'* | '') continue ;; esac
    key=${line%%=*}
    value=${line#*=}
    case "$key" in *[!A-Za-z0-9_]* | '') continue ;; esac
    # Only the stack's own names, so .env can never clobber PATH or ROOT.
    case "$key" in LAKE_* | OPENFGA_* | RUSTFS_* | CLICKHOUSE_* | NEXT_PUBLIC_* | RUST_LOG) ;; *) continue ;; esac
    value=${value%\"}; value=${value#\"}
    printf -v "$key" '%s' "$value"
  done < "$ROOT/.env"
}

# The value of variable $1, or $2 when it is unset or empty.
setting() {
  local v
  eval "v=\${$1:-}"
  if [ -n "$v" ]; then printf '%s' "$v"; else printf '%s' "${2:-}"; fi
}

# Ports, with the .env.example defaults.
ports() {
  PG_PORT=$(setting LAKE_PG_PORT 5442)
  FGA_PORT=$(setting OPENFGA_HTTP_PORT 8090)
  RUSTFS_PORT_=$(setting RUSTFS_PORT 9100)
  CH_PORT=$(setting CLICKHOUSE_HTTP_PORT 8123)
  OLTP_PORT=$(setting LAKE_OLTP_PORT 5443)
  META_PORT=$(setting LAKE_METASTORE_PORT 8480)
  AGENT_PORT=$(setting LAKE_AGENT_PORT 8490)
  PROXY_PORT=$(setting LAKE_AGENT_CATALOG_PROXY 8492)
  GATEWAY_PORT=$(setting LAKE_GATEWAY_PORT 8485)
  WEB_PORT=3470
  META_URL="http://127.0.0.1:$META_PORT"
  GATEWAY_URL_="http://127.0.0.1:$GATEWAY_PORT"
}

# First metastore admin name (LAKE_METASTORE_ADMINS is comma-separated).
admin_name() {
  local admins
  admins=$(setting LAKE_METASTORE_ADMINS admin)
  printf '%s' "${admins%%,*}" | tr -d ' '
}

# Pid listening on TCP port $1 (empty when free).
port_pid() { lsof -nP -t -iTCP:"$1" -sTCP:LISTEN 2>/dev/null | head -n 1; }

port_open() { [ -n "$(port_pid "$1")" ]; }

# HTTP status of GET $1 (000 when nothing answers); extra args go to curl.
http_code() {
  local url=$1; shift
  curl -s -o /dev/null -m 5 -w '%{http_code}' "$@" "$url" 2>/dev/null || true
}

# Polls command "$@" every second for up to $WAIT_SECS (default 60).
wait_for() {
  local secs=${WAIT_SECS:-60} i=0
  while [ "$i" -lt "$secs" ]; do
    if "$@"; then return 0; fi
    sleep 1
    i=$((i + 1))
  done
  return 1
}

pid_file() { printf '%s/%s.pid' "$RUN_DIR" "$1"; }
log_file() { printf '%s/%s.log' "$LOG_DIR" "$1"; }

alive() { [ -n "${1:-}" ] && kill -0 "$1" 2>/dev/null; }

# Process name each component must have, so a recycled pid is never mistaken
# for ours (and never killed).
expected_command() {
  case "$1" in
    metastore) printf 'lake-metastore' ;;
    agent-*) printf 'lake-agent' ;;
    gateway) printf 'lake-query-gateway' ;;
    web) printf 'npm' ;;
  esac
}

# Pid of component $1 if its pid file names a live process of the right kind.
managed_pid() {
  local file pid cmd
  file=$(pid_file "$1")
  [ -f "$file" ] || return 0
  pid=$(cat "$file")
  alive "$pid" || return 0
  cmd=$(ps -o command= -p "$pid" 2>/dev/null || true)
  case "$cmd" in *"$(expected_command "$1")"*) printf '%s' "$pid" ;; esac
}

# True when the listener on port $2 belongs to component pid $1 or its
# process group (npm runs next as a child).
owns_port() {
  local listener
  listener=$(port_pid "$2")
  [ -n "$listener" ] || return 1
  [ "$listener" = "$1" ] && return 0
  [ "$(ps -o pgid= -p "$listener" 2>/dev/null | tr -d ' ')" = "$1" ]
}

# Last lines of a component's log, for a failure message.
show_log() {
  local log
  log=$(log_file "$1")
  [ -f "$log" ] || return 0
  printf -- '--- last lines of %s\n' "${log#$ROOT/}" >&2
  tail -n "${2:-25}" "$log" >&2
}
