#!/usr/bin/env bash
# Seeds the development personas of web/src/lib/session/dev-personas.json
# into a stack started by dev/up.sh, through the public API only: the
# fixtures workspace, demo catalog, schemas and table, a SQL warehouse,
# groups, users, workspace assignments, grants, compute ACLs, the service
# principal (its client secret goes to .local/dev-personas/, mode 600, never
# printed) and the second tenant. Idempotent: existing objects (HTTP 409
# ALREADY_EXISTS) count as done; assignments are reset to the listed
# entitlements; grants and ACL entries are only added, never removed.
#
#   dev/seed-personas.sh [--check]
#
#   --check   after seeding, run each persona's representative calls
#             (dev-personas.json checks) and print PASS/FAIL per call
#
# Acts as the first name in LAKE_METASTORE_ADMINS (account and metastore
# admin) and LAKE_PLATFORM_ADMINS (platform admin); prints no setting value.
set -eu
. "$(dirname "$0")/lib/common.sh"
load_env
ports
command -v jq > /dev/null || die "jq is required"

CHECK=0
for arg in "$@"; do
  case "$arg" in
    --check) CHECK=1 ;;
    -h | --help) sed -n '2,17p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) die "unknown argument $arg (see dev/seed-personas.sh --help)" ;;
  esac
done

# Every file this script writes is private (responses may name secrets).
umask 077
PERSONAS="$ROOT/web/src/lib/session/dev-personas.json"
SECRET_DIR="$ROOT/.local/dev-personas"
mkdir -p "$RUN_DIR" "$SECRET_DIR"
BODY="$RUN_DIR/seed-personas-body.json"
trap 'rm -f "$BODY" "$RUN_DIR/seed-personas-auth"' EXIT
[ -f "$PERSONAS" ] || die "missing ${PERSONAS#"$ROOT"/}"

ADMIN=$(admin_name)
WS=$(jq -r .fixtures.workspace "$PERSONAS")
CATALOG=$(jq -r .fixtures.catalog "$PERSONAS")
TABLE="$CATALOG.$(jq -r .fixtures.table "$PERSONAS")"
WAREHOUSE=$(jq -r .fixtures.warehouse "$PERSONAS")
WARNINGS=0
# Personas whose setup needs a .env change first; their checks are skipped.
PENDING=" "

ok() { printf 'ok    %s\n' "$*"; }
warn() {
  printf 'warn  %s\n' "$*"
  WARNINGS=$((WARNINGS + 1))
}

# Error code and message of the last response (never a secret: error bodies
# carry none).
reason() {
  jq -r '(.error_code // .scimType // "") as $c | (.message // .detail // "") as $m
    | if ($c == "" or ($m | startswith($c))) then $m else "\($c): \($m)" end' "$BODY" 2> /dev/null |
    head -c 300 || true
}

# api TOKEN METHOD PATH [JSON] -> STATUS, response body in $BODY. The token
# goes to curl through a private header file, not its command line.
api() {
  local token=$1 method=$2 path=$3 auth="$RUN_DIR/seed-personas-auth"
  printf 'Authorization: Bearer %s\n' "$token" > "$auth"
  local args=(-s -o "$BODY" -w '%{http_code}' -m 60 -X "$method" -H "@$auth")
  if [ $# -ge 4 ]; then args+=(-H 'Content-Type: application/json' --data "$4"); fi
  STATUS=$(curl "${args[@]}" "$META_URL$path" 2> /dev/null) || STATUS=000
}

done_or_exists() { case "$STATUS" in 200 | 201 | 202 | 204 | 409) return 0 ;; *) return 1 ;; esac; }

uri() { jq -rn --arg v "$1" '$v | @uri'; }

# Dev token of a principal: account "" = the dev account; workspace "" = account level.
dev_token() {
  local name=$1 account=$2 workspace=$3
  if [ -n "$account" ]; then
    printf 'dev:%s@%s/%s' "$name" "$account" "$workspace"
  elif [ -n "$workspace" ]; then
    printf 'dev:%s@%s' "$name" "$workspace"
  else
    printf 'dev:%s' "$name"
  fi
}

ADMIN_TOKEN=$(dev_token "$ADMIN" "" "")
WS_TOKEN=$(dev_token "$ADMIN" "" "$WS")

# --- fixtures ------------------------------------------------------------

ensure_metastore() {
  api "$ADMIN_TOKEN" GET /api/2.1/unity-catalog/metastore_summary
  [ "$STATUS" = 200 ] || die "metastore at $META_URL answered HTTP $STATUS; start the stack with dev/up.sh"
}

# Sets WS_ID (creating the workspace when missing).
ensure_workspace() {
  api "$ADMIN_TOKEN" GET /api/1.0/lake/me
  WS_ID=$(jq -r --arg n "$WS" '.workspaces[]? | select(.name == $n) | .id' "$BODY" | head -n 1)
  if [ -n "$WS_ID" ]; then
    ok "workspace $WS exists"
    return
  fi
  local body plane
  body=$(jq -n --arg n "$WS" '{name: $n}')
  api "$ADMIN_TOKEN" GET /api/1.0/lake/account
  if [ "$(jq -r '.deployment_mode // empty' "$BODY")" = hybrid ]; then
    api "$ADMIN_TOKEN" GET /api/1.0/lake/account/data-planes/registrations
    plane=$(jq -r '.data_planes[0].id // empty' "$BODY")
    [ -n "$plane" ] || die "workspace $WS: a hybrid account needs a registered data plane first"
    body=$(jq -n --arg n "$WS" --arg p "$plane" '{name: $n, data_plane_id: $p}')
  fi
  api "$ADMIN_TOKEN" POST /api/1.0/lake/workspaces "$body"
  [ "$STATUS" = 200 ] || [ "$STATUS" = 201 ] || die "create workspace $WS: HTTP $STATUS $(reason)"
  WS_ID=$(jq -r .id "$BODY")
  ok "workspace $WS created"
}

ensure_catalog() {
  local schema
  api "$WS_TOKEN" POST /api/2.1/unity-catalog/catalogs \
    "$(jq -n --arg n "$CATALOG" '{name: $n, comment: "Development personas demo data"}')"
  done_or_exists || die "create catalog $CATALOG: HTTP $STATUS $(reason)"
  for schema in $(jq -r '.fixtures.schemas[]' "$PERSONAS"); do
    api "$WS_TOKEN" POST /api/2.1/unity-catalog/schemas \
      "$(jq -n --arg n "$schema" --arg c "$CATALOG" '{name: $n, catalog_name: $c}')"
    done_or_exists || die "create schema $CATALOG.$schema: HTTP $STATUS $(reason)"
  done
  ok "catalog $CATALOG and schemas $(jq -r '.fixtures.schemas | join(", ")' "$PERSONAS") exist"
}

# Runs one SQL job in the fixtures workspace as the admin; 0 when it succeeded.
sql_job() {
  local id status i=0
  api "$WS_TOKEN" POST /api/1.0/lake/jobs \
    "$(jq -n --arg c "$CATALOG" --arg s "$1" '{kind: "sql", max_attempts: 3, payload: {catalog: $c, sql: $s}}')"
  case "$STATUS" in 200 | 202) ;; *) return 1 ;; esac
  id=$(jq -r .id "$BODY")
  while [ "$i" -lt 180 ]; do
    api "$WS_TOKEN" GET "/api/1.0/lake/jobs/$id"
    status=$(jq -r '.status // empty' "$BODY")
    case "$status" in succeeded) return 0 ;; failed | cancelled) return 1 ;; esac
    sleep 1
    i=$((i + 1))
  done
  return 1
}

# The demo table, created and filled by SQL jobs through agent-1 when missing.
ensure_table() {
  local rel=${TABLE#"$CATALOG".}
  api "$WS_TOKEN" GET "/api/2.1/unity-catalog/tables/$(uri "$TABLE")"
  if [ "$STATUS" = 200 ]; then
    ok "table $TABLE exists"
    return
  fi
  if sql_job "CREATE TABLE lake.$rel (id INTEGER, region VARCHAR, item VARCHAR, amount DOUBLE)" &&
    sql_job "INSERT INTO lake.$rel VALUES (1, 'emea', 'widget', 9.5), (2, 'amer', 'gadget', 12.0), (3, 'apac', 'gizmo', 4.25), (4, 'emea', 'gadget', 12.0), (5, 'amer', 'widget', 9.5)"; then
    ok "table $TABLE created with 5 rows"
  else
    warn "table $TABLE: SQL job did not succeed (is agent-1 connected? see dev/status.sh); data checks will fail"
  fi
}

# compute_id NAME -> id of the compute of that name in the fixtures workspace (empty when none).
compute_id() {
  api "$WS_TOKEN" GET /api/1.0/lake/computes
  jq -r --arg n "$1" '(.computes // .items // [])[] | select(.name == $n) | .id' "$BODY" | head -n 1
}

ensure_warehouse() {
  WAREHOUSE_ID=$(compute_id "$WAREHOUSE")
  if [ -n "$WAREHOUSE_ID" ]; then
    ok "SQL warehouse $WAREHOUSE exists"
    return
  fi
  api "$WS_TOKEN" POST /api/1.0/lake/computes "$(jq -n --arg n "$WAREHOUSE" \
    '{name: $n, engine: "duckdb", kind: "sql_warehouse", size: "2X-Small", max_workers: 1, auto_stop_minutes: 10}')"
  if [ "$STATUS" = 200 ] || [ "$STATUS" = 201 ]; then
    WAREHOUSE_ID=$(jq -r .id "$BODY")
    ok "SQL warehouse $WAREHOUSE created (stopped; starts on the first query)"
  else
    warn "SQL warehouse $WAREHOUSE: HTTP $STATUS $(reason)"
  fi
}

# --- identities and access -------------------------------------------------

ensure_user() {
  local filter
  filter=$(uri "userName eq \"$1\"")
  api "$ADMIN_TOKEN" GET "/api/2.0/preview/scim/v2/Users?filter=$filter"
  if [ "$(jq -r '.Resources | length' "$BODY" 2> /dev/null)" = 1 ]; then return 0; fi
  api "$ADMIN_TOKEN" POST /api/2.0/preview/scim/v2/Users \
    "$(jq -n --arg n "$1" '{schemas: ["urn:ietf:params:scim:schemas:core:2.0:User"], userName: $n, displayName: $n}')"
  done_or_exists || warn "user $1: HTTP $STATUS $(reason)"
}

# ensure_group NAME MEMBER... ; adds missing members, never removes any.
ensure_group() {
  local name=$1 filter id missing
  shift
  filter=$(uri "displayName eq \"$name\"")
  api "$ADMIN_TOKEN" GET "/api/2.0/preview/scim/v2/Groups?filter=$filter"
  id=$(jq -r '.Resources[0].id // empty' "$BODY")
  if [ -z "$id" ]; then
    api "$ADMIN_TOKEN" POST /api/2.0/preview/scim/v2/Groups "$(jq -n --arg n "$name" \
      '{schemas: ["urn:ietf:params:scim:schemas:core:2.0:Group"], displayName: $n, members: ($ARGS.positional | map({value: .}))}' \
      --args "$@")"
    done_or_exists || die "group $name: HTTP $STATUS $(reason)"
    ok "group $name created with $*"
    return
  fi
  missing=$(jq -c '[.Resources[0].members[]?.value] as $have | $ARGS.positional | map(select(. as $m | $have | index($m) | not))' \
    --args "$@" < "$BODY")
  if [ "$missing" = "[]" ]; then
    ok "group $name has $*"
    return
  fi
  api "$ADMIN_TOKEN" PATCH "/api/2.0/preview/scim/v2/Groups/$id" "$(jq -n --argjson m "$missing" \
    '{schemas: ["urn:ietf:params:scim:api:messages:2.0:PatchOp"], Operations: [{op: "add", path: "members", value: ($m | map({value: .}))}]}')"
  [ "$STATUS" = 200 ] || die "group $name: add members HTTP $STATUS $(reason)"
  ok "group $name: added $(jq -r 'join(", ")' <<< "$missing")"
}

# assign PRINCIPAL ENTITLEMENTS_JSON
assign() {
  api "$WS_TOKEN" PUT "/api/1.0/lake/workspaces/$WS_ID/assignments/$(uri "$1")" \
    "$(jq -n --argjson e "$2" '{entitlements: $e}')"
  [ "$STATUS" = 200 ] || warn "assign $1 to $WS: HTTP $STATUS $(reason)"
}

# grant PRINCIPAL GRANTS_JSON ([{on, name, privileges}])
grant() {
  local principal=$1 g on name
  while IFS= read -r g; do
    on=$(jq -r .on <<< "$g")
    name=$(jq -r .name <<< "$g")
    api "$WS_TOKEN" PATCH "/api/2.1/unity-catalog/permissions/$on/$(uri "$name")" \
      "$(jq -n --arg p "$principal" --argjson a "$(jq -c .privileges <<< "$g")" '{changes: [{principal: $p, add: $a}]}')"
    [ "$STATUS" = 200 ] || warn "grant on $on $name to $principal: HTTP $STATUS $(reason)"
  done < <(jq -c '.[]' <<< "$2")
}

# compute_acl PRINCIPAL COMPUTES_JSON ([{name, level}])
compute_acl() {
  local principal=$1 c cname id
  while IFS= read -r c; do
    cname=$(jq -r .name <<< "$c")
    id=$(compute_id "$cname")
    if [ -z "$id" ]; then
      warn "compute $cname not found in $WS; $principal gets no ACL on it"
      continue
    fi
    api "$WS_TOKEN" PATCH "/api/1.0/lake/permissions/computes/$id" "$(jq -n --arg p "$principal" \
      --arg l "$(jq -r .level <<< "$c")" '{access_control_list: [{principal: $p, permission_level: $l}]}')"
    [ "$STATUS" = 200 ] || warn "compute $cname ACL for $principal: HTTP $STATUS $(reason)"
  done < <(jq -c '.[]' <<< "$2")
}

# Workspace access of a group or principal: entitlements, grants, compute ACLs.
access() {
  local principal=$1 spec=$2
  if [ "$(jq '.entitlements // [] | length' <<< "$spec")" -gt 0 ]; then
    assign "$principal" "$(jq -c .entitlements <<< "$spec")"
  fi
  grant "$principal" "$(jq -c '.grants // []' <<< "$spec")"
  compute_acl "$principal" "$(jq -c '.computes // []' <<< "$spec")"
}

seed_groups() {
  local g name members
  while IFS= read -r g; do
    name=$(jq -r .name <<< "$g")
    members=$(jq -r --arg g "$name" '[.personas[] | select((.setup.groups // []) | index($g)) | .principal] | join(" ")' "$PERSONAS")
    # shellcheck disable=SC2086
    ensure_group "$name" $members
    access "$name" "$g"
    ok "group $name: $(jq -r '.entitlements | join(", ")' <<< "$g") in $WS, grants and compute ACLs"
  done < <(jq -c '.fixtures.groups[]' "$PERSONAS")
}

# The service principal; its client secret is written once, never printed.
seed_service_principal() {
  local principal=$1 spec=$2 filter app id secret_file="$SECRET_DIR/$1.secret" rules name etag
  filter=$(uri "displayName eq \"$principal\"")
  api "$ADMIN_TOKEN" GET "/api/2.0/preview/scim/v2/ServicePrincipals?filter=$filter"
  id=$(jq -r '.Resources[0].id // empty' "$BODY")
  app=$(jq -r '.Resources[0].applicationId // empty' "$BODY")
  if [ -z "$id" ]; then
    api "$ADMIN_TOKEN" POST /api/2.0/preview/scim/v2/ServicePrincipals \
      "$(jq -n --arg n "$principal" '{schemas: ["urn:ietf:params:scim:schemas:core:2.0:ServicePrincipal"], displayName: $n}')"
    [ "$STATUS" = 201 ] || [ "$STATUS" = 200 ] || { warn "service principal $principal: HTTP $STATUS $(reason)"; return; }
    id=$(jq -r .id "$BODY")
    app=$(jq -r .applicationId "$BODY")
    ok "service principal $principal created (application id $app)"
  else
    ok "service principal $principal exists (application id $app)"
  fi
  printf '%s' "$app" > "$SECRET_DIR/$principal.client-id"
  if [ ! -s "$secret_file" ]; then
    api "$ADMIN_TOKEN" POST "/api/1.0/lake/service-principals/$id/secrets"
    if [ "$STATUS" = 200 ] || [ "$STATUS" = 201 ]; then
      jq -j '.secret // empty' "$BODY" > "$secret_file"
      chmod 600 "$secret_file"
      : > "$BODY"
      ok "client secret of $principal saved to ${secret_file#"$ROOT"/} (mode 600, not shown)"
    else
      warn "client secret of $principal: HTTP $STATUS $(reason)"
    fi
  fi
  access "$app" "$spec"
  # SERVICE_PRINCIPAL_USER for the listed principals (read-modify-write with the etag).
  if [ "$(jq '.servicePrincipalUsers // [] | length' <<< "$spec")" -gt 0 ]; then
    name="accounts/$ACCOUNT_ID/servicePrincipals/$app/ruleSets/default"
    api "$ADMIN_TOKEN" GET "/api/1.0/lake/access-control/rule-sets?name=$(uri "$name")"
    if [ "$STATUS" != 200 ]; then
      warn "rule set of $principal: HTTP $STATUS $(reason)"
    else
      etag=$(jq -r .etag "$BODY")
      rules=$(jq -c --argjson add "$(jq -c .servicePrincipalUsers <<< "$spec")" '
        .grant_rules as $r
        | if ([$r[] | select(.role == "SERVICE_PRINCIPAL_USER") | .principals[]] as $have | $add | all(. as $p | $have | index($p)))
          then null
          else ([$r[] | select(.role != "SERVICE_PRINCIPAL_USER")]
            + [{role: "SERVICE_PRINCIPAL_USER",
                principals: ([$r[] | select(.role == "SERVICE_PRINCIPAL_USER") | .principals[]] + $add | unique)}])
          end' "$BODY")
      if [ "$rules" != null ]; then
        api "$ADMIN_TOKEN" PUT /api/1.0/lake/access-control/rule-sets \
          "$(jq -n --arg n "$name" --arg e "$etag" --argjson r "$rules" '{name: $n, etag: $e, grant_rules: $r}')"
        [ "$STATUS" = 200 ] || warn "rule set of $principal: HTTP $STATUS $(reason)"
      fi
    fi
  fi
  ok "service principal $principal: access in $WS"
}

# A second platform account with this persona as its first admin.
seed_tenant() {
  local principal=$1 account=$2 mode=$3
  api "devplatform:$(platform_admin_name)" POST /api/1.0/platform/accounts \
    "$(jq -n --arg n "$account" --arg a "$principal" --arg m "$mode" \
      '{name: $n, display_name: "Dev tenant \($n)", deployment_mode: $m, first_admin: $a}')"
  # The body may hold a one-time deployment token (byoc); it is never shown.
  case "$STATUS" in
    200 | 201) ok "tenant $account created ($mode, first admin $principal)" ;;
    409) ok "tenant $account exists" ;;
    *) warn "tenant $account: HTTP $STATUS $(reason)" ;;
  esac
  : > "$BODY"
}

seed_personas() {
  local p principal account kind spec
  while IFS= read -r p; do
    principal=$(jq -r .principal <<< "$p")
    account=$(jq -r '.account // ""' <<< "$p")
    kind=$(jq -r .setup.kind <<< "$p")
    spec=$(jq -c .setup <<< "$p")
    case "$kind" in
      config) ok "$principal: from .env, nothing to create" ;;
      tenant) seed_tenant "$principal" "$account" "$(jq -r '.deployment_mode // "saas"' <<< "$spec")" ;;
      service_principal) seed_service_principal "$principal" "$spec" ;;
      user)
        ensure_user "$principal"
        if [ "$(jq -r '.workspace // ""' <<< "$p")" = "$WS" ]; then access "$principal" "$spec"; fi
        if [ "$(jq -r '.accountAdmin // false' <<< "$spec")" = true ]; then
          api "$(dev_token "$principal" "" "")" GET /api/1.0/lake/me
          if [ "$(jq -r '.account_admin // false' "$BODY")" != true ]; then
            warn "$principal is not an account admin: there is no API for it; add $principal to LAKE_ACCOUNT_ADMINS in .env (comma-separated, keep the names already there) and restart the metastore (dev/up.sh --restart)"
            PENDING="$PENDING$principal "
            continue
          fi
        fi
        ok "user $principal"
        ;;
      *) warn "$principal: unknown setup.kind $kind" ;;
    esac
  done < <(jq -c '.personas[]' "$PERSONAS")
}

# --- checks ----------------------------------------------------------------

FAILS=0

# Runs one statement on the warehouse through the query gateway as TOKEN;
# sets STATUS and STATE.
run_statement() {
  local token=$1 sql=$2 data id i=0
  STATE=""
  api "$token" POST /api/1.0/lake/data-tokens '{}'
  if [ "$STATUS" != 200 ] && [ "$STATUS" != 201 ]; then return; fi
  data=$(jq -r .token "$BODY")
  : > "$BODY"
  printf 'Authorization: Bearer %s\n' "$data" > "$RUN_DIR/seed-personas-auth"
  STATUS=$(curl -s -o "$BODY" -w '%{http_code}' -m 70 -X POST -H "@$RUN_DIR/seed-personas-auth" \
    -H 'Content-Type: application/json' \
    --data "$(jq -n --arg w "$WAREHOUSE_ID" --arg s "$sql" '{warehouse_id: $w, statement: $s, wait_seconds: 50}')" \
    "$GATEWAY_URL_/api/1.0/lake/statements" 2> /dev/null) || STATUS=000
  [ "$STATUS" = 200 ] || return 0
  STATE=$(jq -r '.status // empty' "$BODY")
  id=$(jq -r .statement_id "$BODY")
  while { [ "$STATE" = pending ] || [ "$STATE" = running ]; } && [ "$i" -lt 60 ]; do
    sleep 2
    curl -s -o "$BODY" -m 30 -H "@$RUN_DIR/seed-personas-auth" "$GATEWAY_URL_/api/1.0/lake/statements/$id" 2> /dev/null || true
    STATE=$(jq -r '.status // empty' "$BODY")
    i=$((i + 1))
  done
}

# OAuth client credentials of a service principal, then TOKEN for it.
oauth_token() {
  local principal=$1
  OAUTH=""
  [ -s "$SECRET_DIR/$principal.secret" ] || { STATUS=000; return; }
  STATUS=$(curl -s -o "$BODY" -w '%{http_code}' -m 30 -X POST \
    --data-urlencode grant_type=client_credentials \
    --data-urlencode "client_id@$SECRET_DIR/$principal.client-id" \
    --data-urlencode "client_secret@$SECRET_DIR/$principal.secret" \
    --data-urlencode "scope=workspace:$WS_ID" \
    "$META_URL/api/1.0/lake/oauth/token" 2> /dev/null) || STATUS=000
  if [ "$STATUS" = 200 ]; then OAUTH=$(jq -r .access_token "$BODY"); fi
  : > "$BODY"
}

check_personas() {
  printf '\n== persona checks (workspace %s)\n' "$WS"
  local p c principal account workspace kind zone token label expect path got
  while IFS= read -r p; do
    principal=$(jq -r .principal <<< "$p")
    account=$(jq -r '.account // ""' <<< "$p")
    kind=$(jq -r .setup.kind <<< "$p")
    zone=$(jq -r .zone <<< "$p")
    case "$PENDING" in *" $principal "*)
      printf 'SKIP  %-14s needs LAKE_ACCOUNT_ADMINS (see the warning above)\n' "$principal"
      continue
      ;;
    esac
    while IFS= read -r c; do
      label=$(jq -r .label <<< "$c")
      expect=$(jq -r .expect <<< "$c")
      workspace=$(jq -r --argjson p "$p" '.workspace // $p.workspace // ""' <<< "$c")
      # The .env names stand in for the config personas (not shown).
      local name=$principal
      if [ "$kind" = config ]; then
        if [ "$zone" = platform ]; then name=$(platform_admin_name); else name=$ADMIN; fi
      fi
      if [ "$zone" = platform ]; then
        token="devplatform:$name"
      else
        token=$(dev_token "$name" "$account" "$workspace")
      fi
      got=""
      STATE=""
      if [ "$(jq -r '.sql // ""' <<< "$c")" != "" ]; then
        run_statement "$token" "$(jq -r .sql <<< "$c")"
        [ -z "$STATE" ] || got=" ($STATE)"
      else
        if [ "$(jq -r '.oauth // false' <<< "$c")" = true ]; then
          oauth_token "$principal"
          if [ "$STATUS" != 200 ]; then
            printf 'FAIL  %-14s %-44s OAuth token HTTP %s\n' "$principal" "$label" "$STATUS"
            FAILS=$((FAILS + 1))
            continue
          fi
          token=$OAUTH
        fi
        path=$(jq -r .path <<< "$c")
        path=${path//\{workspace_id\}/$WS_ID}
        path=${path//\{warehouse_id\}/${WAREHOUSE_ID:-}}
        api "$token" "$(jq -r .method <<< "$c")" "$path"
      fi
      local passed=0
      if [ "$expect" = PERMISSION_DENIED ]; then
        if [ "$STATUS" = 403 ]; then
          passed=1
        elif [ "$STATE" = failed ] && [ "$(jq -r '.error.error_code // empty' "$BODY")" = PERMISSION_DENIED ]; then
          passed=1
          got=" (failed: PERMISSION_DENIED)"
        fi
      elif [ "$STATUS" = "$expect" ] && { [ "$STATUS" != 200 ] || [ -z "$got" ] || [ "$got" = " (succeeded)" ]; }; then
        passed=1
      fi
      if [ "$passed" = 1 ]; then
        printf 'PASS  %-14s %-44s HTTP %s%s\n' "$principal" "$label" "$STATUS" "$got"
      else
        printf 'FAIL  %-14s %-44s HTTP %s%s, expected %s %s\n' "$principal" "$label" "$STATUS" "$got" "$expect" "$(reason)"
        FAILS=$((FAILS + 1))
      fi
    done < <(jq -c '.checks // [] | .[]' <<< "$p")
  done < <(jq -c '.personas[]' "$PERSONAS")
}

main() {
  printf '== dev personas (%s)\n' "${PERSONAS#"$ROOT"/}"
  ensure_metastore
  api "$ADMIN_TOKEN" GET /api/1.0/lake/account
  ACCOUNT_ID=$(jq -r .id "$BODY")
  ensure_workspace
  ensure_catalog
  ensure_table
  ensure_warehouse
  seed_groups
  seed_personas
  if [ "$WARNINGS" -gt 0 ]; then
    printf 'personas seeded with %s warning(s)\n' "$WARNINGS"
  else
    printf 'personas seeded\n'
  fi
  if [ "$CHECK" = 1 ]; then
    check_personas
    [ "$FAILS" = 0 ] || die "$FAILS persona check(s) failed"
    printf 'persona checks: all passed\n'
  fi
}

main
