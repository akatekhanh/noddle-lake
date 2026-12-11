# Per-process environment and start/stop of the services dev/up.sh manages.
# Sourced after dev/lib/common.sh. Mirrors crates/e2e/src/harness/{metastore,
# agent,gateway}.rs, which is the reference for who gets which setting.

# Storage identities: a saas metastore holds them; in hybrid only the agent does.
STORAGE_VARS="LAKE_S3_REGION LAKE_S3_BUCKET LAKE_S3_ACCESS_KEY LAKE_S3_SECRET_KEY
LAKE_STS_ENDPOINT LAKE_STS_ACCESS_KEY LAKE_STS_SECRET_KEY LAKE_STS_ROLE_ARN"

# ENV_ARGS is the NAME=value list handed to `env -i` for one process.
env_reset() {
  ENV_ARGS=("HOME=$HOME" "PATH=$PATH" "USER=${USER:-}" "TMPDIR=${TMPDIR:-/tmp}"
    "LANG=${LANG:-en_US.UTF-8}" "RUST_LOG=$(setting RUST_LOG info)")
}
put() { ENV_ARGS+=("$1=$2"); }
# Passes NAME through from .env when it is set (optionally with a default).
pass() {
  local v
  v=$(setting "$1" "${2:-}")
  [ -z "$v" ] || ENV_ARGS+=("$1=$v")
}
# A path setting, made absolute against the repo root.
abs_path() {
  case "$1" in /*) printf '%s' "$1" ;; *) printf '%s/%s' "$ROOT" "$1" ;; esac
}

serving_secret_dir() { abs_path "$(setting LAKE_SERVING_SECRET_DIR .local/serving-secrets)"; }

metastore_env() {
  local mode=$1 key
  env_reset
  put LAKE_LISTEN "127.0.0.1:$META_PORT"
  put LAKE_DEV_AUTH 1
  for key in LAKE_DATABASE_URL LAKE_OPENFGA_URL LAKE_METASTORE_ADMINS LAKE_ACCOUNT_ADMINS \
    LAKE_TOKEN_KEY LAKE_DATA_TOKEN_KEY LAKE_S3_BUCKET LAKE_AGENT_LEASE_SECS \
    LAKE_CRED_TTL_SECS LAKE_JOB_TOKEN_TTL_SECS LAKE_LIST_SCAN_BUDGET; do
    pass "$key"
  done
  put LAKE_GATEWAY_URL "$(setting LAKE_GATEWAY_URL "$GATEWAY_URL_")"
  # Agent stream server (gRPC + mTLS), certificates from dev/pki.sh.
  put LAKE_AGENT_LISTEN "127.0.0.1:$AGENT_PORT"
  put LAKE_AGENT_SERVER_TLS_CA "$ROOT/dev/pki/ca.pem"
  put LAKE_AGENT_SERVER_TLS_CERT "$ROOT/dev/pki/server.pem"
  put LAKE_AGENT_SERVER_TLS_KEY "$ROOT/dev/pki/server-key.pem"
  put LAKE_DEPLOYMENT_MODE "$mode"
  if [ "$mode" = hybrid ]; then
    # No storage setting at all: the control plane signs grants instead.
    put LAKE_GRANT_SIGNING_KEY "$(abs_path "$(setting LAKE_GRANT_SIGNING_KEY dev/pki/grant-signing-key.pem)")"
  else
    put LAKE_S3_ENDPOINT "$(setting LAKE_S3_ENDPOINT "http://127.0.0.1:$RUSTFS_PORT_")"
    for key in $STORAGE_VARS; do pass "$key"; done
  fi
}

agent_env() {
  local id=$1 mode=$2 key
  env_reset
  put LAKE_CONTROL_URL "https://localhost:$AGENT_PORT"
  put LAKE_AGENT_TLS_CA "$ROOT/dev/pki/ca.pem"
  put LAKE_AGENT_TLS_CERT "$ROOT/dev/pki/$id.pem"
  put LAKE_AGENT_TLS_KEY "$ROOT/dev/pki/$id-key.pem"
  put LAKE_METASTORE_URL "$META_URL"
  put LAKE_WORKER_BIN "$WORKER_BIN"
  put LAKE_AGENT_WORK_DIR "$RUN_DIR/$id-work"
  put LAKE_CLICKHOUSE_URL "$(setting LAKE_CLICKHOUSE_URL "http://127.0.0.1:$CH_PORT")"
  put LAKE_CLICKHOUSE_USER "$(setting LAKE_CLICKHOUSE_USER lake_admin)"
  put LAKE_CLICKHOUSE_PASSWORD "$(setting LAKE_CLICKHOUSE_PASSWORD "$(setting CLICKHOUSE_PASSWORD)")"
  put LAKE_SERVING_SECRET_DIR "$(serving_secret_dir)"
  put LAKE_OLTP_PORT "$OLTP_PORT"
  pass LAKE_OLTP_PASSWORD
  pass LAKE_AGENT_SLOTS
  put LAKE_DEPLOYMENT_MODE "$mode"
  if [ "$mode" = hybrid ]; then
    # The data plane holds the storage identities and verifies grants.
    put LAKE_GRANT_PUBLIC_KEY "$(abs_path "$(setting LAKE_GRANT_PUBLIC_KEY dev/pki/grant-public-key.pem)")"
    put LAKE_AGENT_CATALOG_PROXY "$PROXY_PORT"
    put LAKE_S3_ENDPOINT "$(setting LAKE_S3_ENDPOINT "http://127.0.0.1:$RUSTFS_PORT_")"
    for key in $STORAGE_VARS; do pass "$key"; done
  fi
}

gateway_env() {
  env_reset
  put LAKE_GATEWAY_LISTEN "127.0.0.1:$GATEWAY_PORT"
  pass LAKE_DATA_TOKEN_KEY
  pass LAKE_OPENFGA_URL
  pass LAKE_OPENFGA_STORE
  put LAKE_METASTORE_URL "$META_URL"
  put LAKE_CLICKHOUSE_URL "$(setting LAKE_CLICKHOUSE_URL "http://127.0.0.1:$CH_PORT")"
  put LAKE_SERVING_SECRET_DIR "$(serving_secret_dir)"
  put LAKE_GATEWAY_ALLOWED_ORIGINS "$(setting LAKE_GATEWAY_ALLOWED_ORIGINS "http://localhost:$WEB_PORT")"
}

web_env() {
  env_reset
  # The browser calls the gateway itself, so this is a browser-side URL.
  put NEXT_PUBLIC_LAKE_GATEWAY_URL "$(setting NEXT_PUBLIC_LAKE_GATEWAY_URL "http://localhost:$GATEWAY_PORT")"
  put LAKE_METASTORE_URL "$META_URL"
}

# Starts "$@" in $dir as component $name with ENV_ARGS, in the background and
# in its own process group (set -m in up.sh), so down.sh can stop it together
# with its children (DuckDB workers, next dev).
start_proc() {
  local name=$1 dir=$2; shift 2
  mkdir -p "$RUN_DIR" "$LOG_DIR"
  local log here=$PWD
  log=$(log_file "$name")
  : > "$log"
  # No subshell here: job control (a new process group) only applies to jobs
  # of the script's own shell.
  cd "$dir"
  nohup env -i "${ENV_ARGS[@]}" "$@" >> "$log" 2>&1 < /dev/null &
  STARTED_PID=$!
  cd "$here"
  printf '%s\n' "$STARTED_PID" > "$(pid_file "$name")"
}

# Waits until "$check" passes for component $name; fails fast when the
# process exits, showing its last log lines.
wait_ready() {
  local name=$1 check=$2 secs=${3:-60} i=0 pid
  pid=$(cat "$(pid_file "$name")")
  while [ "$i" -lt "$secs" ]; do
    if ! alive "$pid"; then
      show_log "$name"
      die "$name exited during start (log: .local/logs/$name.log)"
    fi
    if $check; then return 0; fi
    sleep 1
    i=$((i + 1))
  done
  show_log "$name"
  die "$name not ready after ${secs}s (log: .local/logs/$name.log)"
}

# Stops component $name if its pid file names a live process of ours.
stop_proc() {
  local name=$1 pid i=0 target
  pid=$(managed_pid "$name")
  if [ -z "$pid" ]; then
    rm -f "$(pid_file "$name")"
    return 1
  fi
  # A group of its own (started by up.sh): stop children too.
  target=$pid
  [ "$(ps -o pgid= -p "$pid" | tr -d ' ')" = "$pid" ] && target=-$pid
  kill -TERM -- "$target" 2>/dev/null || true
  while alive "$pid" && [ "$i" -lt 15 ]; do sleep 1; i=$((i + 1)); done
  if alive "$pid"; then kill -KILL -- "$target" 2>/dev/null || true; fi
  rm -f "$(pid_file "$name")"
  return 0
}
