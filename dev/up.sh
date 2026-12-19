#!/usr/bin/env bash
# Starts the whole local stack with one command:
#   Docker services (dev/compose.yaml, Keycloak and Mailpit included),
#   storage and sign-in bootstrap and dev PKI when missing, one build of the
#   Rust binaries, then metastore, agent-1, query gateway, AI gateway and
#   the web console in the background.
#
#   dev/up.sh [--saas|--hybrid] [--byoc] [--no-web] [--no-web-hosts] [--no-build] [--no-seed] [--restart]
#
#   --saas / --hybrid  process mode of the main metastore (default:
#                      LAKE_DEPLOYMENT_MODE in .env, else saas); the bootstrap
#                      account has the same mode
#   --byoc             also a dedicated byoc deployment of platform account
#                      LAKE_BYOC_ACCOUNT_NAME (default byoc-dev): metastore
#                      :8580 (database metastore_byoc), agent stream :8590,
#                      agent-byoc, gateway :8585; the main stack is its
#                      platform plane
#   --no-web           do not start the web console (port 3470)
#   --no-web-hosts     serve every console on localhost:3470 under its path
#                      root (/platform, /account, /w/<workspace>) instead of
#                      one host per console (architecture.yaml#web_app.hosts:
#                      platform.<domain>, <account>.admin.<domain>,
#                      <deployment_name>.<domain>; <domain> is LAKE_WEB_DOMAIN,
#                      default localhost)
#   --no-build         skip cargo build (use the binaries already in target/b)
#   --no-seed          skip dev/seed-personas.sh (the dev personas: Keycloak
#                      users and their directory side)
#   --restart          stop the managed processes first (picks up new code)
#
# Idempotent: a component this script already started is reused. A port held
# by anything else is refused. Pids in .local/run/, logs in .local/logs/.
# Stop with dev/down.sh; check with dev/status.sh; test with dev/smoke.sh.
set -eu
. "$(dirname "$0")/lib/common.sh"
. "$(dirname "$0")/lib/procs.sh"

MODE=""
BYOC=0
WEB=1
BUILD=1
SEED=1
RESTART=0
for arg in "$@"; do
  case "$arg" in
    --saas) MODE=saas ;;
    --hybrid) MODE=hybrid ;;
    --byoc) BYOC=1 ;;
    --no-web) WEB=0 ;;
    --no-web-hosts) WEB_HOSTS=0 ;;
    --no-build) BUILD=0 ;;
    --no-seed) SEED=0 ;;
    --restart) RESTART=1 ;;
    -h | --help) sed -n '2,32p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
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
  step "docker services (postgres, openfga, rustfs, clickhouse, oltp, keycloak, mailpit)"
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
    LAKE_SERVING_SECRET_DIR LAKE_METASTORE_ADMINS LAKE_PG_MIGRATOR_PASSWORD LAKE_PG_APP_PASSWORD \
    LAKE_PG_SCHEDULER_PASSWORD LAKE_PG_PLATFORM_PASSWORD LAKE_PG_OPENFGA_PASSWORD \
    LAKE_PG_KEYCLOAK_PASSWORD LAKE_KEYCLOAK_ADMIN_PASSWORD LAKE_KEYCLOAK_ADMIN_CLIENT_SECRET \
    LAKE_WEB_OIDC_CLIENT_SECRET LAKE_WEB_STAFF_OIDC_CLIENT_SECRET LAKE_WEB_SESSION_KEY \
    LAKE_AUTH_SIGNING_KEY LAKE_AUTH_STAFF_SIGNING_KEY LAKE_DEV_PERSONA_PASSWORD; do
    [ -n "$(setting "$key")" ] || missing="$missing $key"
  done
  if [ -z "$missing" ]; then
    say "bootstrap: .env already has the storage, token and sign-in settings"
    return
  fi
  step "bootstrap (missing in .env:$missing)"
  "$ROOT/dev/bootstrap.sh" --write > /dev/null || die "dev/bootstrap.sh failed"
  load_env
  ports
}

# Keycloak and Mailpit again, after the bootstrap: compose recreates them
# when .env gained their settings. Not waited for here (Keycloak takes a
# while); wait_identity does before the personas are seeded.
start_identity() {
  "${COMPOSE[@]}" up -d --quiet-pull keycloak mailpit >> "$LOG_DIR/compose.log" 2>&1 ||
    say "warning: docker compose up keycloak mailpit failed (log: .local/logs/compose.log)"
}

keycloak_ready() {
  [ "$(http_code "$KEYCLOAK_URL/realms/accounts/.well-known/openid-configuration")" = 200 ] &&
    [ "$(http_code "$KEYCLOAK_URL/realms/staff/.well-known/openid-configuration")" = 200 ]
}

# Sign-in needs Keycloak; the rest of the stack does not, so a Keycloak that
# does not come up is a warning (dev tokens still work).
wait_identity() {
  step "identity provider (Keycloak $KEYCLOAK_URL, Mailpit http://localhost:$MAILPIT_UI_PORT)"
  if WAIT_SECS=180 wait_for keycloak_ready; then
    say "keycloak ready: realms accounts and staff"
  else
    say "warning: Keycloak's realms did not answer within 180s; SSO sign-in is unavailable."
    say "  an existing volume needs keycloak_owner and database keycloak: dev/backup.sh, then dev/db-roles.sh;"
    say "  see: docker compose -f dev/compose.yaml --env-file .env logs keycloak"
  fi
}

pki() {
  step "dev PKI (dev/pki/)"
  # Idempotent: keeps a current set. The printed lines are file paths, which
  # this script sets itself, so they are discarded.
  "$ROOT/dev/pki.sh" --agents 2 > /dev/null || die "dev/pki.sh failed"
  if [ "$BYOC" = 1 ]; then
    "$ROOT/dev/pki.sh" agent "$BYOC_AGENT_ID" > /dev/null || die "dev/pki.sh agent $BYOC_AGENT_ID failed"
  fi
}

build() {
  [ "$BUILD" = 1 ] || { say "build: skipped (--no-build)"; return; }
  step "cargo build (CARGO_TARGET_DIR=${CARGO_TARGET_DIR#$ROOT/})"
  (cd "$ROOT" && cargo build -q -p lake-metastore -p lake-agent -p lake-query-gateway \
    -p lake-ai-gateway) ||
    die "cargo build failed"
  # Always release: debug DuckDB asserts next to the release-built extensions
  # (see crates/e2e/src/harness/build.rs).
  (cd "$ROOT" && cargo build -q --release -p lake-worker) || die "cargo build of lake-worker failed"
  say "built lake-metastore, lake-agent, lake-query-gateway, lake-ai-gateway (debug), lake-worker (release)"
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

# A metastore ($AGENT_LOG) logs "agent connected ... agent-1" once the mTLS
# stream is up.
agent_connections() {
  grep 'agent connected' "$(log_file "$AGENT_LOG")" 2>/dev/null |
    grep -c -e "$AGENT_ID\$" -e "${AGENT_ID}[^-0-9A-Za-z]" || true
}
agent_ready() {
  [ "$(agent_connections)" -gt "$AGENT_BEFORE" ] &&
    { [ "$MODE" != hybrid ] || port_open "$PROXY_PORT"; }
}

start_agent() {
  AGENT_ID=agent-1
  AGENT_LOG=metastore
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
  step "query gateway on $DEV_BIND:$GATEWAY_PORT"
  already_running gateway "$GATEWAY_PORT" && return
  gateway_env
  mkdir -p "$(serving_secret_dir)"
  start_proc gateway "$ROOT" "$BIN_DIR/lake-query-gateway"
  wait_ready gateway gateway_ready 60
  say "gateway ready (pid $STARTED_PID)"
}

ai_gateway_ready() { owns_port "$STARTED_PID" "$AI_GATEWAY_PORT"; }

start_ai_gateway() {
  step "AI gateway on $DEV_BIND:$AI_GATEWAY_PORT"
  already_running ai-gateway "$AI_GATEWAY_PORT" && return
  ai_gateway_env
  start_proc ai-gateway "$ROOT" "$BIN_DIR/lake-ai-gateway"
  wait_ready ai-gateway ai_gateway_ready 60
  say "AI gateway ready (pid $STARTED_PID)"
}

# --- byoc: one dedicated deployment beside the main stack -----------------

# The platform account: createAccount on the main metastore as a platform
# admin. Its deployment token is shown once; it goes straight into a private
# file and is never printed. Reused on later runs.
byoc_account() {
  local name resp code body
  name=$(byoc_account_name)
  step "byoc: platform account $name (createAccount on the main metastore)"
  if [ -s "$BYOC_TOKEN_FILE" ] && [ -s "$BYOC_ACCOUNT_FILE" ]; then
    say "byoc: account reused (id in ${BYOC_ACCOUNT_FILE#"$ROOT"/}, token in ${BYOC_TOKEN_FILE#"$ROOT"/})"
    return
  fi
  command -v jq > /dev/null || die "jq is required for --byoc"
  body=$(jq -n --arg n "$name" --arg a "$(admin_name)" \
    '{name: $n, display_name: "Dev byoc deployment", deployment_mode: "byoc", first_admin: $a}')
  resp="$RUN_DIR/byoc-create-account.json"
  code=$(umask 077 && curl -s -o "$resp" -w '%{http_code}' -m 60 -X POST \
    -H "Authorization: Bearer devplatform:$(platform_admin_name)" \
    -H 'Content-Type: application/json' --data "$body" \
    "$META_URL/api/1.0/platform/accounts") || code=000
  case "$code" in
    200 | 201) ;;
    409)
      rm -f "$resp"
      die "byoc: account $name already exists on the platform but ${BYOC_TOKEN_FILE#"$ROOT"/} is missing (the token is shown only once); set LAKE_BYOC_ACCOUNT_NAME to a new name in .env"
      ;;
    *)
      local message
      message=$(jq -r '.error_code + ": " + .message' "$resp" 2>/dev/null || true)
      rm -f "$resp"
      die "byoc: createAccount answered HTTP $code ${message}"
      ;;
  esac
  (umask 077 && jq -j '.deployment_token // empty' "$resp" > "$BYOC_TOKEN_FILE")
  chmod 600 "$BYOC_TOKEN_FILE"
  jq -r '.id // empty' "$resp" > "$BYOC_ACCOUNT_FILE"
  rm -f "$resp"
  [ -s "$BYOC_TOKEN_FILE" ] && [ -s "$BYOC_ACCOUNT_FILE" ] ||
    { rm -f "$BYOC_TOKEN_FILE" "$BYOC_ACCOUNT_FILE"; die "byoc: createAccount returned no id or deployment_token"; }
  say "byoc: account $name created (id $(cat "$BYOC_ACCOUNT_FILE")); deployment token saved to ${BYOC_TOKEN_FILE#"$ROOT"/} (mode 600)"
}

# The deployment's own database on the dev Postgres, created when missing
# (never dropped).
byoc_database() {
  local psql=("${COMPOSE[@]}" exec -T postgres psql -U lake -d metastore -v ON_ERROR_STOP=1 -tA)
  local found owner
  found=$("${psql[@]}" -c "SELECT 1 FROM pg_database WHERE datname = '$BYOC_DATABASE'") ||
    die "byoc: cannot query the dev Postgres"
  if [ "$found" = 1 ]; then
    say "byoc: database $BYOC_DATABASE exists"
    return
  fi
  # lake_owner once the roles exist (migration 0029), so lake_migrator can
  # migrate it.
  owner=$("${psql[@]}" -c "SELECT coalesce((SELECT rolname FROM pg_roles WHERE rolname = 'lake_owner'), 'lake')") ||
    die "byoc: cannot query the dev Postgres"
  "${psql[@]}" -c "CREATE DATABASE $BYOC_DATABASE OWNER $owner" > /dev/null ||
    die "byoc: CREATE DATABASE $BYOC_DATABASE failed"
  say "byoc: database $BYOC_DATABASE created"
}

byoc_metastore_ready() {
  [ "$(http_code "$BYOC_META_URL/api/2.1/unity-catalog/metastore_summary" \
    -H "Authorization: Bearer $(byoc_admin_token)")" = 200 ] && port_open "$BYOC_AGENT_PORT"
}

start_byoc_metastore() {
  step "byoc: metastore on 127.0.0.1:$BYOC_META_PORT, agent stream on :$BYOC_AGENT_PORT"
  already_running metastore-byoc "$BYOC_META_PORT" "$BYOC_AGENT_PORT" && return
  byoc_metastore_env
  start_proc metastore-byoc "$ROOT" "$BIN_DIR/lake-metastore"
  # The first start creates the account from the pulled record.
  wait_ready metastore-byoc byoc_metastore_ready 120
  say "byoc: metastore ready (pid $STARTED_PID)"
}

start_byoc_agent() {
  AGENT_ID=$BYOC_AGENT_ID
  AGENT_LOG=metastore-byoc
  step "byoc: agent $AGENT_ID"
  already_running "$AGENT_ID" && return
  AGENT_BEFORE=$(agent_connections)
  byoc_agent_env
  mkdir -p "$RUN_DIR/$AGENT_ID-work"
  # Not hybrid: no catalog proxy port to wait for.
  local main_mode=$MODE
  MODE=byoc
  start_proc "$AGENT_ID" "$ROOT" "$BIN_DIR/lake-agent"
  wait_ready "$AGENT_ID" agent_ready 60
  MODE=$main_mode
  say "byoc: $AGENT_ID connected to the deployment's agent stream (pid $STARTED_PID)"
}

byoc_gateway_ready() { owns_port "$STARTED_PID" "$BYOC_GATEWAY_PORT"; }

start_byoc_gateway() {
  step "byoc: query gateway on $DEV_BIND:$BYOC_GATEWAY_PORT (serves only the byoc account)"
  already_running gateway-byoc "$BYOC_GATEWAY_PORT" && return
  byoc_gateway_env
  mkdir -p "$(byoc_secret_dir)"
  start_proc gateway-byoc "$ROOT" "$BIN_DIR/lake-query-gateway"
  wait_ready gateway-byoc byoc_gateway_ready 60
  say "byoc: gateway ready (pid $STARTED_PID)"
}

start_byoc() {
  [ "$BYOC" = 1 ] || return 0
  byoc_account
  byoc_database
  start_byoc_metastore
  start_byoc_agent
  start_byoc_gateway
  byoc_account_name > "$BYOC_MARKER"
}

# The dev personas (web/src/lib/session/dev-personas.json): Keycloak users
# and their directory side through the public API. Idempotent and cheap; a
# failure is only a warning.
seed_personas() {
  [ "$SEED" = 1 ] || return 0
  step "dev personas (dev/seed-personas.sh)"
  "$ROOT/dev/seed-personas.sh" > "$LOG_DIR/seed-personas.log" 2>&1 || {
    show_log seed-personas 15
    say "warning: dev/seed-personas.sh failed; the stack is up, the dev personas may be incomplete"
    return 0
  }
  grep '^warn' "$LOG_DIR/seed-personas.log" || true
  say "dev personas seeded (log: .local/logs/seed-personas.log; verify with dev/seed-personas.sh --check)"
}

web_ready() { [ "$(http_code "http://127.0.0.1:$WEB_PORT/sign-in")" = 200 ]; }

start_web() {
  [ "$WEB" = 1 ] || return 0
  step "web console on $DEV_BIND:$WEB_PORT"
  already_running web "$WEB_PORT" && return
  if [ ! -d "$ROOT/web/node_modules" ]; then
    say "web: npm install"
    (cd "$ROOT/web" && npm install --no-audit --no-fund) || die "npm install failed"
  fi
  web_env
  # Loopback unless LAKE_DEV_BIND_HOST says otherwise (see ports() in common.sh).
  start_proc web "$ROOT/web" npm run dev -- --hostname "$DEV_BIND"
  # The first request compiles the page, which takes a while.
  wait_ready web web_ready 240
  say "web console ready (pid $STARTED_PID): http://localhost:$WEB_PORT"
}

# The console URLs: one host per console (web_app.hosts), or the path roots
# on localhost with --no-web-hosts. Workspace hosts need jq and a metastore.
print_urls() {
  [ "$WEB" = 1 ] || return 0
  step "console URLs"
  say "sign-in:    Keycloak $KEYCLOAK_URL (persona emails: dev/seed-personas.sh; password LAKE_DEV_PERSONA_PASSWORD in .env)"
  say "mail:       http://localhost:$MAILPIT_UI_PORT (invitations)"
  local domain
  domain=$(web_domain)
  if [ -z "$domain" ]; then
    say "platform:   http://localhost:$WEB_PORT/platform"
    say "account:    http://localhost:$WEB_PORT/account"
    say "workspace:  http://localhost:$WEB_PORT/w/<workspace>"
    return
  fi
  say "platform:   http://platform.$domain:$WEB_PORT"
  say "account:    http://$(dev_account_name).admin.$domain:$WEB_PORT"
  local hosts=""
  if command -v jq > /dev/null; then
    hosts=$(curl -s -m 5 -H "Authorization: Bearer dev:$(admin_name)" \
      "$META_URL/api/1.0/lake/account/workspaces" 2>/dev/null |
      jq -r --arg d "$domain" --arg p "$WEB_PORT" \
        '.workspaces[]? | select(.deployment_name) | "\(.name): http://\(.deployment_name).\($d):\($p)"' 2>/dev/null) || hosts=""
  fi
  if [ -n "$hosts" ]; then
    printf '%s\n' "$hosts" | sed 's/^/workspace:  /'
  else
    say "workspace:  http://<deployment_name>.$domain:$WEB_PORT"
  fi
  say "(sign in with SSO on any of them; http://localhost:$WEB_PORT/sign-in sends each user to their host)"
}

main() {
  ensure_env_file
  mkdir -p "$RUN_DIR" "$LOG_DIR"
  if [ "$RESTART" = 1 ]; then "$ROOT/dev/down.sh"; fi
  start_docker
  bootstrap_if_needed
  start_identity
  pki
  build
  start_metastore
  start_agent
  start_gateway
  start_ai_gateway
  start_byoc
  wait_identity
  seed_personas
  start_web
  step "status"
  "$ROOT/dev/status.sh"
  print_urls
}

main
