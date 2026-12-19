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
# The byoc deployment's data plane keeps its own reader passwords.
byoc_secret_dir() { printf '%s-byoc' "$(serving_secret_dir)"; }

# A URL the browser reaches a dev gateway at: $1 (the web console's
# setting) when set, else http://localhost:$2. Not LAKE_GATEWAY_URL /
# LAKE_AI_GATEWAY_URL: those are loopback addresses for server-side callers.
browser_url() {
  setting "$1" "http://localhost:$2"
}

# Settings every metastore process gets, whichever plane it serves.
# $1 HTTP listen address, $2 agent stream listen address.
metastore_base_env() {
  local key
  env_reset
  put LAKE_LISTEN "$1"
  put LAKE_DEV_AUTH 1
  for key in LAKE_OPENFGA_URL LAKE_METASTORE_ADMINS LAKE_S3_BUCKET LAKE_AGENT_LEASE_SECS \
    LAKE_CRED_TTL_SECS LAKE_JOB_TOKEN_TTL_SECS LAKE_LIST_SCAN_BUDGET \
    LAKE_SYSTEM_EXPORT_INTERVAL_SECS LAKE_AUDIT_RETENTION_DAYS; do
    pass "$key"
  done
  # Agent stream server (gRPC + mTLS), certificates from dev/pki.sh.
  put LAKE_AGENT_LISTEN "$2"
  put LAKE_AGENT_SERVER_TLS_CA "$ROOT/dev/pki/ca.pem"
  put LAKE_AGENT_SERVER_TLS_CERT "$ROOT/dev/pki/server.pem"
  put LAKE_AGENT_SERVER_TLS_KEY "$ROOT/dev/pki/server-key.pem"
}

# Storage identities for a metastore that vends credentials (saas, byoc).
storage_env() {
  local key
  put LAKE_S3_ENDPOINT "$(setting LAKE_S3_ENDPOINT "http://127.0.0.1:$RUSTFS_PORT_")"
  for key in $STORAGE_VARS; do pass "$key"; done
}

# The main metastore: control and governance planes for saas and hybrid
# accounts, and the platform plane (platform admins, byoc records).
metastore_env() {
  local mode=$1 key
  metastore_base_env "127.0.0.1:$META_PORT" "127.0.0.1:$AGENT_PORT"
  database_env metastore
  for key in LAKE_ACCOUNT_ADMINS LAKE_TOKEN_KEY LAKE_DATA_TOKEN_KEY LAKE_ACCOUNT_NAME; do
    pass "$key"
  done
  # Data tokens hand the browser its gateways (DataToken.gateway_url,
  # ai_gateway_url): browser-side URLs, as the web console's own.
  put LAKE_GATEWAY_URL "$(browser_url NEXT_PUBLIC_LAKE_GATEWAY_URL "$GATEWAY_PORT")"
  put LAKE_AI_GATEWAY_URL "$(browser_url NEXT_PUBLIC_LAKE_AI_GATEWAY_URL "$AI_GATEWAY_PORT")"
  put LAKE_PLATFORM_ADMINS "$(platform_admins)"
  # Agent identities of the managed data plane (in hybrid: the bootstrap
  # account's data plane); agent-1 is the one dev/up.sh runs.
  put LAKE_MANAGED_AGENTS "$(setting LAKE_MANAGED_AGENTS agent-1)"
  put LAKE_DEPLOYMENT_MODE "$mode"
  # hybrid: no storage setting at all, the control plane signs grants
  # instead; saas: the key lets this process host hybrid accounts too.
  put LAKE_GRANT_SIGNING_KEY "$(abs_path "$(setting LAKE_GRANT_SIGNING_KEY dev/pki/grant-signing-key.pem)")"
  [ "$mode" = hybrid ] || storage_env
  sign_in_env
}

# Sign-in (ADR-016) of the main metastore: platform tokens for the dev
# Keycloak's ID tokens (exchangeToken) and Keycloak's admin API for the
# Organizations. Only once LAKE_AUTH_SIGNING_KEY is set (dev/bootstrap.sh
# --write): the metastore refuses a signing key without its issuer, and the
# staff issuer and staff key go together. Dev tokens stay (LAKE_DEV_AUTH).
sign_in_env() {
  [ -n "$(setting LAKE_AUTH_SIGNING_KEY)" ] || return 0
  pass LAKE_AUTH_SIGNING_KEY
  pass LAKE_AUTH_SIGNING_KEY_PREVIOUS
  pass LAKE_AUTH_ISSUER
  pass LAKE_AUTH_TOKEN_TTL_SECS
  put LAKE_AUTH_OIDC_ISSUER "$(setting LAKE_AUTH_OIDC_ISSUER "$KEYCLOAK_URL/realms/accounts")"
  put LAKE_AUTH_OIDC_CLIENT_ID "$(setting LAKE_AUTH_OIDC_CLIENT_ID lake-console)"
  if [ -n "$(setting LAKE_AUTH_STAFF_SIGNING_KEY)" ]; then
    pass LAKE_AUTH_STAFF_SIGNING_KEY
    pass LAKE_AUTH_STAFF_SIGNING_KEY_PREVIOUS
    put LAKE_AUTH_STAFF_OIDC_ISSUER "$(setting LAKE_AUTH_STAFF_OIDC_ISSUER "$KEYCLOAK_URL/realms/staff")"
    put LAKE_AUTH_STAFF_OIDC_CLIENT_ID "$(setting LAKE_AUTH_STAFF_OIDC_CLIENT_ID lake-platform-console)"
  fi
  if [ -n "$(setting LAKE_KEYCLOAK_ADMIN_CLIENT_SECRET)" ]; then
    put LAKE_KEYCLOAK_URL "$KEYCLOAK_URL"
    put LAKE_KEYCLOAK_REALM "$(setting LAKE_KEYCLOAK_REALM accounts)"
    put LAKE_KEYCLOAK_ADMIN_CLIENT_ID "$(setting LAKE_KEYCLOAK_ADMIN_CLIENT_ID lake-metastore)"
    pass LAKE_KEYCLOAK_ADMIN_CLIENT_SECRET
    pass LAKE_KEYCLOAK_ORG_DOMAIN
  fi
}

# LAKE_DATABASE_URL with the database name replaced by $1.
database_url_for() {
  local url query=""
  url=$(setting LAKE_DATABASE_URL)
  case "$url" in *'?'*) query="?${url#*\?}"; url=${url%%\?*} ;; esac
  printf '%s/%s%s' "${url%/*}" "$1" "$query"
}

# The control-plane service logins (ADR-036 default; DB1): role, the .env
# setting holding its password, the metastore setting its URL goes to.
SERVICE_LOGINS="lake_app:LAKE_PG_APP_PASSWORD:LAKE_DATABASE_URL_APP
lake_scheduler:LAKE_PG_SCHEDULER_PASSWORD:LAKE_DATABASE_URL_SCHEDULER
lake_platform:LAKE_PG_PLATFORM_PASSWORD:LAKE_DATABASE_URL_PLATFORM
lake_migrator:LAKE_PG_MIGRATOR_PASSWORD:LAKE_MIGRATE_DATABASE_URL"

# Percent-encodes $1 for the user-info part of a URL.
urlencode() {
  local s=$1 out="" c i
  for ((i = 0; i < ${#s}; i++)); do
    c=${s:i:1}
    case "$c" in [A-Za-z0-9._~-]) out="$out$c" ;; *) out="$out$(printf '%%%02X' "'$c")" ;; esac
  done
  printf '%s' "$out"
}

# LAKE_DATABASE_URL logging in as role $1 with password setting $2, on
# database $3.
login_url_for() {
  local url scheme rest
  url=$(database_url_for "$3")
  scheme=${url%%://*}
  rest=${url#*://}
  case "$rest" in *@*) rest=${rest##*@} ;; esac
  printf '%s://%s:%s@%s' "$scheme" "$1" "$(urlencode "$(setting "$2")")" "$rest"
}

# True when every service password is in .env and every service role can
# log in (dev/db-roles.sh, or dev/postgres-init.sql on a fresh volume).
# Asked once; a fallback is reported once.
DB_LOGINS=""
db_logins_ready() {
  if [ -z "$DB_LOGINS" ]; then
    DB_LOGINS=0
    local line role key ready=1 n
    while IFS= read -r line; do
      key=${line#*:}; key=${key%%:*}
      [ -n "$(setting "$key")" ] || ready=0
    done <<< "$SERVICE_LOGINS"
    if [ "$ready" = 1 ]; then
      n=$("${COMPOSE[@]}" exec -T postgres psql -X -U lake -d postgres -tA -c \
        "SELECT count(*) FROM pg_roles WHERE rolname IN ('lake_app', 'lake_scheduler', 'lake_platform', 'lake_migrator') AND rolcanlogin AND NOT rolsuper AND NOT rolbypassrls" 2> /dev/null || true)
      [ "$n" = 4 ] && DB_LOGINS=1
    fi
    if [ "$DB_LOGINS" = 1 ]; then
      say "database: metastores log in as lake_app, lake_scheduler, lake_platform; migrations as lake_migrator"
    else
      say "database: metastores log in as the superuser with SET ROLE (ADR-036 fallback); dev/db-roles.sh gives the service roles LOGIN"
    fi
  fi
  [ "$DB_LOGINS" = 1 ]
}

# True when lake_purger can log in (dev/db-roles.sh).
purger_login_ready() {
  local n
  n=$("${COMPOSE[@]}" exec -T postgres psql -X -U lake -d postgres -tA -c \
    "SELECT count(*) FROM pg_roles WHERE rolname = 'lake_purger' AND rolcanlogin AND NOT rolsuper AND NOT rolbypassrls" 2> /dev/null || true)
  [ "$n" = 1 ]
}

# Database settings of a metastore on database $1: the service logins when
# they are ready, else the superuser URL (the metastore warns). Never both.
database_env() {
  local line role key var
  if db_logins_ready; then
    while IFS= read -r line; do
      role=${line%%:*}; key=${line#*:}; var=${key#*:}; key=${key%%:*}
      put "$var" "$(login_url_for "$role" "$key" "$1")"
    done <<< "$SERVICE_LOGINS"
    put LAKE_DEV_AUTO_MIGRATE 1
    # The account purge (ADR-039): optional, off until lake_purger can log in.
    if [ -n "$(setting LAKE_PG_PURGER_PASSWORD)" ] && purger_login_ready; then
      put LAKE_DATABASE_URL_PURGER "$(login_url_for lake_purger LAKE_PG_PURGER_PASSWORD "$1")"
    fi
  else
    put LAKE_DATABASE_URL "$(database_url_for "$1")"
  fi
}

# One byoc token key (64 hex characters), created once under BYOC_KEYS_DIR.
# A dedicated deployment shares no key with the platform plane.
byoc_key() {
  local file="$BYOC_KEYS_DIR/$1"
  if [ ! -s "$file" ]; then
    (umask 077 && mkdir -p "$BYOC_KEYS_DIR" &&
      od -An -tx1 -N32 /dev/urandom | tr -d ' \n' > "$file")
  fi
  cat "$file"
}

# The byoc deployment's metastore: one account, pulled from the platform
# plane (the main metastore) with the deployment token, which it reads from
# a file - the token is never in its environment or argv.
byoc_metastore_env() {
  metastore_base_env "127.0.0.1:$BYOC_META_PORT" "127.0.0.1:$BYOC_AGENT_PORT"
  database_env "$BYOC_DATABASE"
  put LAKE_TOKEN_KEY "$(byoc_key token-key)"
  put LAKE_DATA_TOKEN_KEY "$(byoc_key data-token-key)"
  put LAKE_GATEWAY_URL "http://localhost:$BYOC_GATEWAY_PORT"
  put LAKE_DEPLOYMENT_MODE byoc
  put LAKE_PLATFORM_URL "$META_URL"
  put LAKE_DEPLOYMENT_ACCOUNT_ID "$(cat "$BYOC_ACCOUNT_FILE")"
  put LAKE_DEPLOYMENT_TOKEN_FILE "$BYOC_TOKEN_FILE"
  pass LAKE_PLATFORM_PULL_SECS
  # The deployment's own managed data plane.
  put LAKE_MANAGED_AGENTS "$BYOC_AGENT_ID"
  storage_env
}

# $1 agent id (certificate agent-<n>.pem), $2 mode, $3 agent stream port,
# $4 metastore URL, $5 serving secret dir.
agent_env_for() {
  local id=$1 mode=$2 key
  env_reset
  put LAKE_CONTROL_URL "https://localhost:$3"
  put LAKE_AGENT_TLS_CA "$ROOT/dev/pki/ca.pem"
  put LAKE_AGENT_TLS_CERT "$ROOT/dev/pki/$id.pem"
  put LAKE_AGENT_TLS_KEY "$ROOT/dev/pki/$id-key.pem"
  put LAKE_METASTORE_URL "$4"
  put LAKE_WORKER_BIN "$WORKER_BIN"
  put LAKE_AGENT_WORK_DIR "$RUN_DIR/$id-work"
  put LAKE_CLICKHOUSE_URL "$(setting LAKE_CLICKHOUSE_URL "http://127.0.0.1:$CH_PORT")"
  put LAKE_CLICKHOUSE_USER "$(setting LAKE_CLICKHOUSE_USER lake_admin)"
  put LAKE_CLICKHOUSE_PASSWORD "$(setting LAKE_CLICKHOUSE_PASSWORD "$(setting CLICKHOUSE_PASSWORD)")"
  put LAKE_SERVING_SECRET_DIR "$5"
  # ClickHouse limits (DB5, ADR-041 default): split DDL/loader logins, host
  # restrictions and reader MAX overrides; unset = lake_admin as before.
  for key in LAKE_CLICKHOUSE_DDL_PASSWORD LAKE_CLICKHOUSE_LOADER_PASSWORD \
    LAKE_CLICKHOUSE_AGENT_HOSTS LAKE_CLICKHOUSE_READER_HOSTS \
    LAKE_CLICKHOUSE_READER_MAX_BYTES_TO_READ LAKE_CLICKHOUSE_READER_MAX_CONCURRENT_QUERIES_FOR_USER \
    LAKE_CLICKHOUSE_READER_MAX_EXECUTION_TIME LAKE_CLICKHOUSE_READER_MAX_MEMORY_USAGE \
    LAKE_CLICKHOUSE_READER_MAX_MEMORY_USAGE_FOR_USER LAKE_CLICKHOUSE_READER_MAX_RESULT_BYTES \
    LAKE_CLICKHOUSE_READER_MAX_RESULT_ROWS LAKE_CLICKHOUSE_READER_MAX_ROWS_TO_READ \
    LAKE_CLICKHOUSE_READER_MAX_THREADS; do
    pass "$key"
  done
  # vector_sync embeddings (phase 10): the data plane's AI gateway.
  put LAKE_AI_GATEWAY_URL "$(setting LAKE_AI_GATEWAY_URL "$AI_GATEWAY_URL_")"
  # ai.gateway_requests exports read the AI gateway's payload log.
  put LAKE_AI_GATEWAY_PAYLOAD_DIR "$(abs_path "$(setting LAKE_AI_GATEWAY_PAYLOAD_DIR .local/run/ai-payloads)")"
  put LAKE_OLTP_PORT "$OLTP_PORT"
  pass LAKE_OLTP_PASSWORD
  pass LAKE_AGENT_SLOTS
  # stream_ingest (ADR-031): KAFKA connections' sasl_password, from the
  # data plane's secret store (shared with the gateways).
  put LAKE_SECRET_STORE_DIR "$(abs_path "$(setting LAKE_SECRET_STORE_DIR .local/run/secrets)")"
  put LAKE_SECRET_STORE_KEY_FILE "$(secret_store_key)"
  put LAKE_DEPLOYMENT_MODE "$mode"
  if [ "$mode" = hybrid ]; then
    # The data plane holds the storage identities and verifies grants.
    put LAKE_GRANT_PUBLIC_KEY "$(abs_path "$(setting LAKE_GRANT_PUBLIC_KEY dev/pki/grant-public-key.pem)")"
    put LAKE_AGENT_CATALOG_PROXY "$PROXY_PORT"
    storage_env
  fi
}

agent_env() {
  agent_env_for "$1" "$2" "$AGENT_PORT" "$META_URL" "$(serving_secret_dir)"
}

byoc_agent_env() {
  agent_env_for "$BYOC_AGENT_ID" byoc "$BYOC_AGENT_PORT" "$BYOC_META_URL" "$(byoc_secret_dir)"
}

# $1 listen port, $2 metastore URL, $3 serving secret dir, $4 data-token key.
gateway_env_for() {
  env_reset
  put LAKE_GATEWAY_LISTEN "$DEV_BIND:$1"
  put LAKE_DATA_TOKEN_KEY "$4"
  pass LAKE_OPENFGA_URL
  put LAKE_METASTORE_URL "$2"
  put LAKE_CLICKHOUSE_URL "$(setting LAKE_CLICKHOUSE_URL "http://127.0.0.1:$CH_PORT")"
  put LAKE_SERVING_SECRET_DIR "$3"
  put LAKE_GATEWAY_ALLOWED_ORIGINS "$(with_workspace_hosts "$(setting LAKE_GATEWAY_ALLOWED_ORIGINS "http://localhost:$WEB_PORT")")"
  put LAKE_SECRET_STORE_DIR "$(abs_path "$(setting LAKE_SECRET_STORE_DIR .local/run/secrets)")"
  put LAKE_SECRET_STORE_KEY_FILE "$(secret_store_key)"
  pass LAKE_SECRET_SWEEP_SECS
  # generateDatabaseCredential mints logins with the OLTP admin login, as the
  # agent does; without it the gateway issues no database credentials.
  put LAKE_OLTP_PORT "$OLTP_PORT"
  pass LAKE_OLTP_PASSWORD
}

# The data plane's secret-store key (putSecret values, encrypted at rest):
# a dev-only random key, made once, never committed.
secret_store_key() {
  local file
  file="$(abs_path "$(setting LAKE_SECRET_STORE_KEY_FILE .local/run/secret-store.key)")"
  if [ ! -s "$file" ]; then
    mkdir -p "$(dirname "$file")"
    (umask 077 && openssl rand -hex 32 >"$file")
  fi
  printf '%s' "$file"
}

# The main gateway serves every account of the main metastore: the
# account comes from each data token. LAKE_OPENFGA_STORE names the bootstrap
# account's store, for tokens without account claims (until the phase-5
# metastore issues them).
gateway_env() {
  gateway_env_for "$GATEWAY_PORT" "$META_URL" "$(serving_secret_dir)" "$(setting LAKE_DATA_TOKEN_KEY)"
  put LAKE_OPENFGA_STORE "$(setting LAKE_OPENFGA_STORE noddle-lake)"
}

# The byoc gateway serves exactly the deployment's account, and only full
# tokens (no LAKE_OPENFGA_STORE).
byoc_gateway_env() {
  gateway_env_for "$BYOC_GATEWAY_PORT" "$BYOC_META_URL" "$(byoc_secret_dir)" "$(byoc_key data-token-key)"
  put LAKE_GATEWAY_ACCOUNT_ID "$(cat "$BYOC_ACCOUNT_FILE")"
}

# The AI gateway (phase 10, ADR-026) of the main data plane. Provider keys
# of OPENAI_COMPATIBLE connections are their `api_key` secret option in the
# data plane's secret store, which it shares with the query gateway (same
# directory and key file; putConnectionSecrets writes them); payload logs
# spool under PAYLOAD_DIR.
ai_gateway_env() {
  env_reset
  put LAKE_AI_GATEWAY_LISTEN "$DEV_BIND:$AI_GATEWAY_PORT"
  put LAKE_DATA_TOKEN_KEY "$(setting LAKE_DATA_TOKEN_KEY)"
  pass LAKE_OPENFGA_URL
  put LAKE_OPENFGA_STORE "$(setting LAKE_OPENFGA_STORE noddle-lake)"
  put LAKE_METASTORE_URL "$META_URL"
  put LAKE_SECRET_STORE_DIR "$(abs_path "$(setting LAKE_SECRET_STORE_DIR .local/run/secrets)")"
  put LAKE_SECRET_STORE_KEY_FILE "$(secret_store_key)"
  put LAKE_AI_GATEWAY_PAYLOAD_DIR "$(abs_path "$(setting LAKE_AI_GATEWAY_PAYLOAD_DIR .local/run/ai-payloads)")"
  put LAKE_AI_GATEWAY_SCRATCH_DIR "$(abs_path "$(setting LAKE_AI_GATEWAY_SCRATCH_DIR .local/run/ai-scratch)")"
  put LAKE_AI_GATEWAY_ALLOWED_ORIGINS "$(with_workspace_hosts "$(setting LAKE_AI_GATEWAY_ALLOWED_ORIGINS "http://localhost:$WEB_PORT")")"
  pass LAKE_WORKER_EXTENSION_DIR
}

web_env() {
  env_reset
  # The browser calls the gateway itself, so this is a browser-side URL.
  put NEXT_PUBLIC_LAKE_GATEWAY_URL "$(setting NEXT_PUBLIC_LAKE_GATEWAY_URL "http://localhost:$GATEWAY_PORT")"
  put LAKE_METASTORE_URL "$META_URL"
  # Host names besides localhost that may load the dev server (next.config.ts).
  pass LAKE_WEB_DEV_ALLOWED_HOSTS
  # One host per console (web_app.hosts); unset with --no-web-hosts. The
  # bootstrap account names the dev account's host; the handoff key between
  # hosts is random per start unless .env sets one (never printed).
  local domain
  domain=$(web_domain)
  [ -z "$domain" ] || put LAKE_WEB_DOMAIN "$domain"
  put LAKE_ACCOUNT_NAME "$(dev_account_name)"
  # Sealed session cookies and handoff codes (32 bytes, base64; random per
  # start when unset). LAKE_WEB_SESSION_SECRET is the older name.
  pass LAKE_WEB_SESSION_KEY
  pass LAKE_WEB_SESSION_SECRET
  # Sign-in through the dev Keycloak (ADR-016): the accounts realm for the
  # account and workspace consoles, the staff realm for the platform console.
  put LAKE_AUTH_OIDC_ISSUER "$(setting LAKE_AUTH_OIDC_ISSUER "$KEYCLOAK_URL/realms/accounts")"
  put LAKE_AUTH_OIDC_CLIENT_ID "$(setting LAKE_AUTH_OIDC_CLIENT_ID lake-console)"
  pass LAKE_WEB_OIDC_CLIENT_SECRET
  put LAKE_AUTH_STAFF_OIDC_ISSUER "$(setting LAKE_AUTH_STAFF_OIDC_ISSUER "$KEYCLOAK_URL/realms/staff")"
  put LAKE_AUTH_STAFF_OIDC_CLIENT_ID "$(setting LAKE_AUTH_STAFF_OIDC_CLIENT_ID lake-platform-console)"
  pass LAKE_WEB_STAFF_OIDC_CLIENT_SECRET
  # The static dev-token form: only when .env asks for it (off by default).
  pass LAKE_WEB_DEV_SIGN_IN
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
