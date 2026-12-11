#!/usr/bin/env bash
# End-to-end smoke test of a stack started by dev/up.sh. Prints PASS/FAIL per
# step and exits non-zero on the first failure:
#   catalog + schema (admin) -> SQL jobs create and fill a table through
#   agent-1 -> a mart copies it into ClickHouse -> a data token queries the
#   mart through the gateway.
# Uses catalog `smoke` (kept across runs) and per-run table and mart names.
#
#   dev/smoke.sh
set -eu
. "$(dirname "$0")/lib/common.sh"
load_env
ports
command -v jq > /dev/null || die "jq is required"

ADMIN=$(admin_name)
AUTH="Authorization: Bearer dev:$ADMIN"
API="$META_URL/api"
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
  pass "$label (job $id succeeded via $(jq -r '.claimed_by // "?"' "$BODY"))"
}

call GET /2.1/unity-catalog/metastore_summary
[ "$STATUS" = 200 ] || fail "metastore answers as $ADMIN (HTTP $STATUS)"
pass "metastore answers as $ADMIN"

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

QUERY=$(jq -n --arg t "$TARGET" '{sql: ("SELECT count(*) AS n, sum(amount) AS total FROM " + $t)}')
STATUS=$(curl -s -o "$BODY" -w '%{http_code}' -m 30 -X POST "$GATEWAY_URL_/api/1.0/lake/query" \
  -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' --data "$QUERY" || echo 000)
[ "$STATUS" = 200 ] || fail "gateway query (HTTP $STATUS)"
ROWS=$(jq -c .rows "$BODY")
case "$ROWS" in '[[3,25.75]]' | '[["3",25.75]]' | '[[3,"25.75"]]' | '[["3","25.75"]]') ;; *) fail "gateway query returned $ROWS, expected 3 rows totalling 25.75" ;; esac
pass "gateway query on $TARGET returns $ROWS"
rm -f "$BODY"
printf '\nsmoke: all steps passed\n'
