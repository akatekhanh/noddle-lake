# Persona checks of dev/seed-personas.sh --check: each persona's representative
# calls (dev-personas.json checks) with dev tokens, PASS/FAIL per call.
# Sourced by dev/seed-personas.sh (uses its api, BODY, WS, WS_ID, WAREHOUSE_ID,
# PENDING and dev_token); bash 3.2 compatible.
# shellcheck shell=bash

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
