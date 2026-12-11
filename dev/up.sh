#!/usr/bin/env bash
# Starts the whole local stack with one command:
#   Docker services (dev/compose.yaml), storage bootstrap and dev PKI when
#   missing, one build of the Rust binaries, then metastore, agent-1, query
#   gateway and the web console in the background.
#
#   dev/up.sh [--saas|--hybrid] [--no-web] [--no-build] [--restart]
#
#   --saas / --hybrid  deployment mode (default: LAKE_DEPLOYMENT_MODE in .env, else saas)
#   --no-web           do not start the web console (port 3470)
#   --no-build         skip cargo build (use the binaries already in target/b)
#   --restart          stop the managed processes first (picks up new code)
#
# Idempotent: a component this script already started is reused. A port held
# by anything else is refused. Pids in .local/run/, logs in .local/logs/.
# Stop with dev/down.sh; check with dev/status.sh; test with dev/smoke.sh.
set -eu
. "$(dirname "$0")/lib/common.sh"
. "$(dirname "$0")/lib/procs.sh"

MODE=""
WEB=1
BUILD=1
RESTART=0
for arg in "$@"; do
  case "$arg" in
    --saas) MODE=saas ;;
    --hybrid) MODE=hybrid ;;
    --no-web) WEB=0 ;;
    --no-build) BUILD=0 ;;
    --restart) RESTART=1 ;;
    -h | --help) sed -n '2,17p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) die "unknown argument $arg (see dev/up.sh --help)" ;;
  esac
done

# Background jobs get a process group each, so down.sh stops their children too.
set -m

ensure_env_file() {
  if [ ! -f "$ROOT/.env" ]; then
    cp "$ROOT/.env.example" "$ROOT/.env"
    say "created .env from .env.example (placeholder values, local only)"
  fi
  load_env
  [ -n "$MODE" ] || MODE=$(setting LAKE_DEPLOYMENT_MODE saas)
  case "$MODE" in saas | hybrid) ;; *) die "LAKE_DEPLOYMENT_MODE must be saas or hybrid" ;; esac
  ports
}

container_healthy() {
  local id
  id=$("${COMPOSE[@]}" ps -q "$1" 2>/dev/null)
  [ -n "$id" ] && [ "$(docker inspect -f '{{.State.Health.Status}}' "$id" 2>/dev/null)" = healthy ]
}
docker_ready() {
  container_healthy postgres && container_healthy oltp &&
    [ "$(http_code "http://127.0.0.1:$FGA_PORT/healthz")" = 200 ] &&
    [ "$(http_code "http://127.0.0.1:$CH_PORT/ping")" = 200 ] &&
    [ "$(http_code "http://127.0.0.1:$RUSTFS_PORT_/")" != 000 ]
}

start_docker() {
  step "docker services (postgres, openfga, rustfs, clickhouse, oltp)"
  # Compose progress is noisy; keep it in a log and show it only on failure.
  if ! "${COMPOSE[@]}" up -d --quiet-pull > "$LOG_DIR/compose.log" 2>&1; then
    show_log compose 40
    die "docker compose up failed"
  fi
  WAIT_SECS=120 wait_for docker_ready || die "docker services not healthy after 120s; see: docker compose -f dev/compose.yaml --env-file .env ps / logs"
  say "docker services healthy"
}

# bootstrap.sh prints secrets on stdout; only its progress (stderr) is shown.
bootstrap_if_needed() {
  local key missing=""
  for key in LAKE_DATABASE_URL LAKE_OPENFGA_URL LAKE_S3_ENDPOINT LAKE_S3_ACCESS_KEY \
    LAKE_S3_SECRET_KEY LAKE_STS_SECRET_KEY LAKE_TOKEN_KEY LAKE_DATA_TOKEN_KEY \
    LAKE_SERVING_SECRET_DIR LAKE_METASTORE_ADMINS; do
    [ -n "$(setting "$key")" ] || missing="$missing $key"
  done
  if [ -z "$missing" ]; then
    say "bootstrap: .env already has the storage and token settings"
    return
  fi
  step "bootstrap (missing in .env:$missing)"
  "$ROOT/dev/bootstrap.sh" --write > /dev/null || die "dev/bootstrap.sh failed"
  load_env
  ports
}

pki() {
  step "dev PKI (dev/pki/)"
  # Idempotent: keeps a current set. The printed lines are file paths, which
  # this script sets itself, so they are discarded.
  "$ROOT/dev/pki.sh" --agents 2 > /dev/null || die "dev/pki.sh failed"
}

build() {
  [ "$BUILD" = 1 ] || { say "build: skipped (--no-build)"; return; }
  step "cargo build (CARGO_TARGET_DIR=${CARGO_TARGET_DIR#$ROOT/})"
  (cd "$ROOT" && cargo build -q -p lake-metastore -p lake-agent -p lake-query-gateway) ||
    die "cargo build failed"
  # Always release: debug DuckDB asserts next to the release-built extensions
  # (see crates/e2e/src/harness/build.rs).
  (cd "$ROOT" && cargo build -q --release -p lake-worker) || die "cargo build of lake-worker failed"
  say "built lake-metastore, lake-agent, lake-query-gateway (debug), lake-worker (release)"
}

# Reuses component $1 when we started it; refuses ports held by anything else.
# Returns 0 when it is already running.
already_running() {
  local name=$1 pid port listener
  shift
  pid=$(managed_pid "$name")
  if [ -n "$pid" ]; then
    say "$name: already running (pid $pid), reused; dev/up.sh --restart picks up new code"
    return 0
  fi
  for port in "$@"; do
    listener=$(port_pid "$port")
    [ -z "$listener" ] && continue
    die "$name: port $port is taken by pid $listener ($(ps -o comm= -p "$listener" 2>/dev/null)), not started by dev/up.sh; stop it or change the port in .env"
  done
  return 1
}

metastore_ready() {
  [ "$(http_code "$META_URL/api/2.1/unity-catalog/metastore_summary" \
    -H "Authorization: Bearer dev:$(admin_name)")" = 200 ] && port_open "$AGENT_PORT"
}

start_metastore() {
  step "metastore ($MODE) on 127.0.0.1:$META_PORT, agent stream on :$AGENT_PORT"
  local mode_file="$RUN_DIR/mode"
  if already_running metastore "$META_PORT" "$AGENT_PORT"; then
    [ "$(cat "$mode_file" 2>/dev/null)" = "$MODE" ] ||
      die "the running metastore is $(cat "$mode_file" 2>/dev/null || echo unknown), not $MODE; run dev/up.sh --restart --$MODE"
    return
  fi
  metastore_env "$MODE"
  start_proc metastore "$ROOT" "$BIN_DIR/lake-metastore"
  printf '%s\n' "$MODE" > "$mode_file"
  wait_ready metastore metastore_ready 120
  say "metastore ready (pid $STARTED_PID)"
}

# The metastore logs "agent connected ... agent-1" once the mTLS stream is up.
agent_connections() {
  grep 'agent connected' "$(log_file metastore)" 2>/dev/null | grep -c "$AGENT_ID" || true
}
agent_ready() {
  [ "$(agent_connections)" -gt "$AGENT_BEFORE" ] &&
    { [ "$MODE" != hybrid ] || port_open "$PROXY_PORT"; }
}

start_agent() {
  AGENT_ID=agent-1
  step "agent $AGENT_ID ($MODE)"
  local ports=""
  [ "$MODE" = hybrid ] && ports=$PROXY_PORT
  # shellcheck disable=SC2086
  already_running "$AGENT_ID" $ports && return
  AGENT_BEFORE=$(agent_connections)
  agent_env "$AGENT_ID" "$MODE"
  mkdir -p "$RUN_DIR/$AGENT_ID-work"
  start_proc "$AGENT_ID" "$ROOT" "$BIN_DIR/lake-agent"
  wait_ready "$AGENT_ID" agent_ready 60
  say "$AGENT_ID connected to the agent stream (pid $STARTED_PID)"
}

gateway_ready() { owns_port "$STARTED_PID" "$GATEWAY_PORT"; }

start_gateway() {
  step "query gateway on 127.0.0.1:$GATEWAY_PORT"
  already_running gateway "$GATEWAY_PORT" && return
  gateway_env
  mkdir -p "$(serving_secret_dir)"
  start_proc gateway "$ROOT" "$BIN_DIR/lake-query-gateway"
  wait_ready gateway gateway_ready 60
  say "gateway ready (pid $STARTED_PID)"
}

web_ready() { [ "$(http_code "http://127.0.0.1:$WEB_PORT/sign-in")" = 200 ]; }

start_web() {
  [ "$WEB" = 1 ] || return 0
  step "web console on 127.0.0.1:$WEB_PORT"
  already_running web "$WEB_PORT" && return
  if [ ! -d "$ROOT/web/node_modules" ]; then
    say "web: npm install"
    (cd "$ROOT/web" && npm install --no-audit --no-fund) || die "npm install failed"
  fi
  web_env
  # Loopback only, like every other dev port; reach it through an SSH tunnel.
  start_proc web "$ROOT/web" npm run dev -- --hostname 127.0.0.1
  # The first request compiles the page, which takes a while.
  wait_ready web web_ready 240
  say "web console ready (pid $STARTED_PID): http://localhost:$WEB_PORT"
}

main() {
  ensure_env_file
  mkdir -p "$RUN_DIR" "$LOG_DIR"
  if [ "$RESTART" = 1 ]; then "$ROOT/dev/down.sh"; fi
  start_docker
  bootstrap_if_needed
  pki
  build
  start_metastore
  start_agent
  start_gateway
  start_web
  step "status"
  "$ROOT/dev/status.sh"
}

main
