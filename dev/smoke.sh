#!/usr/bin/env bash
# End-to-end smoke test of a stack started by dev/up.sh. Prints PASS/FAIL per
# step and exits non-zero on the first failure:
#   catalog + schema (admin) -> SQL jobs create and fill a table through
#   agent-1 -> a mart copies it into ClickHouse -> a data token queries the
#   mart through the gateway.
# With --byoc (after dev/up.sh --byoc) the same steps run again on the byoc
# deployment (its jobs must run on agent-byoc), then neither side accepts
# the other's tokens.
# Uses catalog `smoke` (kept across runs) and per-run table and mart names.
#
#   dev/smoke.sh [--byoc]
set -eu
. "$(dirname "$0")/lib/common.sh"
load_env
ports
command -v jq > /dev/null || die "jq is required"

BYOC=0
for arg in "$@"; do
  case "$arg" in
    --byoc) BYOC=1 ;;
    -h | --help) sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) die "unknown argument $arg (see dev/smoke.sh --help)" ;;
  esac
done

ADMIN=$(admin_name)
RUN_ID=$(date +%Y%m%d%H%M%S)
CATALOG=smoke
SCHEMA=s1
TABLE="orders_$RUN_ID"
MART="smoke_mart_$RUN_ID"
BODY="$RUN_DIR/smoke-body.json"
mkdir -p "$RUN_DIR"

pass() { printf 'PASS  %s\n' "$1"; }
fail() {
  printf 'FAIL  %s\n' "$1"
  [ -s "$BODY" ] && printf '      response: %s\n' "$(head -c 600 "$BODY")"
  exit 1
}

# call METHOD PATH [JSON] -> sets STATUS, response body in $BODY
call() {
  local args=(-s -o "$BODY" -w '%{http_code}' -X "$1" -H "$AUTH" -m 30)
  [ $# -ge 3 ] && args+=(-H 'Content-Type: application/json' --data "$3")
  STATUS=$(curl "${args[@]}" "$API$2" 2>/dev/null || echo 000)
}

# Polls getJob until a terminal status (180 s); sets JOB_STATUS.
wait_job() {
  local i=0
  JOB_STATUS=""
  while [ "$i" -lt 180 ]; do
    call GET "/1.0/lake/jobs/$1"
    JOB_STATUS=$(jq -r '.status // empty' "$BODY" 2>/dev/null || true)
    case "$JOB_STATUS" in succeeded | failed | cancelled) return 0 ;; esac
    sleep 1
    i=$((i + 1))
  done
}

sql_job() {
  local label=$1 sql=$2 payload id
  payload=$(jq -n --arg c "$CATALOG" --arg s "$sql" \
    '{kind: "sql", max_attempts: 3, payload: {catalog: $c, sql: $s}}')
  call POST /1.0/lake/jobs "$payload"
  [ "$STATUS" = 202 ] || [ "$STATUS" = 200 ] || fail "$label: submitJob HTTP $STATUS"
  id=$(jq -r .id "$BODY")
  wait_job "$id"
  [ "$JOB_STATUS" = succeeded ] || fail "$label: job $id ended ${JOB_STATUS:-in time-out}"
  local agent
  agent=$(jq -r '.claimed_by // "?"' "$BODY")
  [ -z "$AGENT" ] || [ "$agent" = "$AGENT" ] || fail "$label: job $id ran on $agent, not $AGENT"
  pass "$label (job $id succeeded via $agent)"
}

# gateway_query URL TOKEN SQL -> STATUS, response in $BODY
gateway_query() {
  local query
  query=$(jq -n --arg s "$3" '{sql: $s}')
  STATUS=$(curl -s -o "$BODY" -w '%{http_code}' -m 30 -X POST "$1/api/1.0/lake/query" \
    -H "Authorization: Bearer $2" -H 'Content-Type: application/json' --data "$query") || STATUS=000
}

# summary_status METASTORE_URL DEV_TOKEN -> HTTP status of getMetastoreSummary
summary_status() {
  http_code "$1/api/2.1/unity-catalog/metastore_summary" -H "Authorization: Bearer $2"
}

# One plane: PLANE label, API base, AUTH header, GATEWAY base, AGENT that
# must run the jobs (empty: any). Leaves its data token in TOKEN.
smoke_plane() {
  call GET /2.1/unity-catalog/metastore_summary
  [ "$STATUS" = 200 ] || fail "$PLANE: metastore answers as $WHO (HTTP $STATUS)"
  pass "$PLANE: metastore answers as $WHO"

  call POST /2.1/unity-catalog/catalogs "{\"name\": \"$CATALOG\"}"
  case "$STATUS" in 200 | 201 | 409) ;; *) fail "create catalog $CATALOG (HTTP $STATUS)" ;; esac
  call POST /2.1/unity-catalog/schemas "{\"name\": \"$SCHEMA\", \"catalog_name\": \"$CATALOG\"}"
  case "$STATUS" in 200 | 201 | 409) ;; *) fail "create schema $CATALOG.$SCHEMA (HTTP $STATUS)" ;; esac
  pass "catalog $CATALOG and schema $SCHEMA exist"

  sql_job "SQL job creates lake.$SCHEMA.$TABLE" \
    "CREATE TABLE lake.$SCHEMA.$TABLE (id INTEGER, item VARCHAR, amount DOUBLE)"
  sql_job "SQL job inserts 3 rows" \
    "INSERT INTO lake.$SCHEMA.$TABLE VALUES (1, 'widget', 9.5), (2, 'gadget', 12.0), (3, 'gizmo', 4.25)"

  call POST /1.0/lake/serving/marts "{\"name\": \"$MART\", \"source_table\": \"$CATALOG.$SCHEMA.$TABLE\"}"
  [ "$STATUS" = 202 ] || [ "$STATUS" = 200 ] || [ "$STATUS" = 201 ] || fail "create mart $MART (HTTP $STATUS)"
  COPY_JOB=$(jq -r .last_job_id "$BODY")
  TARGET=$(jq -r .target_table "$BODY")
  wait_job "$COPY_JOB"
  [ "$JOB_STATUS" = succeeded ] || fail "mart $MART: serve_copy job $COPY_JOB ended ${JOB_STATUS:-in time-out}"
  pass "mart $MART copied into ClickHouse (job $COPY_JOB)"

  call POST /1.0/lake/data-tokens '{}'
  [ "$STATUS" = 200 ] || [ "$STATUS" = 201 ] || fail "data token (HTTP $STATUS)"
  TOKEN=$(jq -r .token "$BODY")
  : > "$BODY"
  pass "data token issued (value not shown)"

  gateway_query "$GATEWAY" "$TOKEN" "SELECT count(*) AS n, sum(amount) AS total FROM $TARGET"
  [ "$STATUS" = 200 ] || fail "gateway query (HTTP $STATUS)"
  ROWS=$(jq -c .rows "$BODY")
  case "$ROWS" in '[[3,25.75]]' | '[["3",25.75]]' | '[[3,"25.75"]]' | '[["3","25.75"]]') ;; *) fail "gateway query returned $ROWS, expected 3 rows totalling 25.75" ;; esac
  pass "gateway query on $TARGET returns $ROWS"
}

PLANE=main
WHO=$ADMIN
API="$META_URL/api"
AUTH="Authorization: Bearer dev:$ADMIN"
GATEWAY=$GATEWAY_URL_
AGENT=""
smoke_plane
MAIN_TOKEN=$TOKEN

if [ "$BYOC" = 1 ]; then
  [ -s "$BYOC_ACCOUNT_FILE" ] || die "no byoc deployment (run dev/up.sh --byoc first)"
  printf '\n'
  PLANE=byoc
  WHO="$(byoc_admin_token)"
  WHO=${WHO#dev:}
  API="$BYOC_META_URL/api"
  AUTH="Authorization: Bearer $(byoc_admin_token)"
  GATEWAY=$BYOC_GATEWAY_URL_
  AGENT=$BYOC_AGENT_ID
  smoke_plane
  BYOC_DATA_TOKEN=$TOKEN

  printf '\n'
  gateway_query "$BYOC_GATEWAY_URL_" "$MAIN_TOKEN" "SELECT 1"
  [ "$STATUS" = 401 ] || [ "$STATUS" = 403 ] || fail "byoc gateway accepted a main-stack data token (HTTP $STATUS)"
  pass "byoc gateway refuses a main-stack data token (HTTP $STATUS)"
  gateway_query "$GATEWAY_URL_" "$BYOC_DATA_TOKEN" "SELECT 1"
  [ "$STATUS" = 401 ] || [ "$STATUS" = 403 ] || fail "main gateway accepted a byoc data token (HTTP $STATUS)"
  pass "main gateway refuses a byoc data token (HTTP $STATUS)"
  STATUS=$(summary_status "$BYOC_META_URL" "dev:$ADMIN")
  [ "$STATUS" != 200 ] || fail "byoc metastore serves the main stack's bootstrap account"
  pass "byoc metastore serves only its own account (bootstrap account: HTTP $STATUS)"
  STATUS=$(summary_status "$META_URL" "$(byoc_admin_token)")
  [ "$STATUS" != 200 ] || fail "main metastore serves the byoc account's principals"
  pass "main metastore does not serve the byoc account (HTTP $STATUS)"
fi

rm -f "$BODY"
printf '\nsmoke: all steps passed\n'
