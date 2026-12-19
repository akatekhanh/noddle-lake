# The identity side of the dev personas (ADR-016), sourced by
# dev/seed-personas.sh (uses its api, BODY, RUN_DIR, PERSONAS, ADMIN, ok,
# warn, reason, uri and dev_token); bash 3.2 compatible.
#
# - Directory: every person persona is a user of its account with its email
#   (SCIM emails[primary]); a config persona's user is named after the .env
#   name standing in for it (LAKE_METASTORE_ADMINS).
# - Keycloak: each account has its Organization in realm accounts (alias and
#   name = the account name, domain <account>.lake.example); each account
#   persona is a user there (username = email, verified, password
#   LAKE_DEV_PERSONA_PASSWORD, no required action) and a member of its
#   account's Organization; staff personas are users of realm staff
#   (username = the staff name the metastore knows).
# Keycloak is reached as its bootstrap admin (master realm, admin-cli) with
# LAKE_KEYCLOAK_ADMIN_PASSWORD; passwords go to curl and jq through private
# files only, never their command lines, and are never printed.
# shellcheck shell=bash

KC_URL="$KEYCLOAK_URL"
KC_AUTH="$RUN_DIR/seed-personas-kc-auth"
KC_SECRET="$RUN_DIR/seed-personas-kc-secret"
KC_IN="$RUN_DIR/seed-personas-kc-in.json"
KC_OK=0
KC_AT=-1000
trap 'rm -f "$BODY" "$RUN_DIR/seed-personas-auth" "$KC_AUTH" "$KC_SECRET" "$KC_IN"' EXIT

# The account a persona belongs to (null = the dev bootstrap account).
persona_account() {
  local a
  a=$(jq -r '.account // ""' <<< "$1")
  [ -n "$a" ] || a=$(dev_account_name)
  printf '%s' "$a"
}

# The principal name the stack knows a persona by: config personas stand in
# for the .env names.
persona_name() {
  local principal kind zone
  principal=$(jq -r .principal <<< "$1")
  kind=$(jq -r .setup.kind <<< "$1")
  zone=$(jq -r .zone <<< "$1")
  if [ "$kind" = config ]; then
    if [ "$zone" = platform ]; then principal=$(platform_admin_name); else principal=$ADMIN; fi
  fi
  printf '%s' "$principal"
}

# Person personas with an email, one JSON object per line.
email_personas() { jq -c '.personas[] | select(.signIn != false and (.email // "") != "")' "$PERSONAS"; }

# --- Keycloak admin API ------------------------------------------------------

# A fresh admin token into $KC_AUTH (admin-cli tokens live 60 s: renewed
# after 40). Returns 1 when Keycloak refuses.
kc_login() {
  [ $((SECONDS - KC_AT)) -ge 40 ] || return 0
  local code
  printf '%s' "$(setting LAKE_KEYCLOAK_ADMIN_PASSWORD)" > "$KC_SECRET"
  code=$(curl -s -o "$BODY" -w '%{http_code}' -m 30 -X POST \
    --data-urlencode grant_type=password --data-urlencode client_id=admin-cli \
    --data-urlencode username=admin --data-urlencode "password@$KC_SECRET" \
    "$KC_URL/realms/master/protocol/openid-connect/token" 2> /dev/null) || code=000
  : > "$KC_SECRET"
  [ "$code" = 200 ] || return 1
  printf 'Authorization: Bearer %s\n' "$(jq -r '.access_token // empty' "$BODY" 2> /dev/null || true)" > "$KC_AUTH"
  : > "$BODY"
  KC_AT=$SECONDS
}

# kc METHOD PATH [JSON | @FILE] -> KC_STATUS, response in $BODY. PATH is
# under /admin/realms.
kc() {
  local method=$1 path=$2
  kc_login || { KC_STATUS=401; return; }
  local args=(-s -o "$BODY" -w '%{http_code}' -m 30 -X "$method" -H "@$KC_AUTH")
  if [ $# -ge 3 ]; then args+=(-H 'Content-Type: application/json' --data "$3"); fi
  KC_STATUS=$(curl "${args[@]}" "$KC_URL/admin/realms$path" 2> /dev/null) || KC_STATUS=000
}

kc_reason() { jq -r '.errorMessage // .error_description // .error // empty' "$BODY" 2> /dev/null | head -c 200 || true; }

# Sets KC_OK when Keycloak answers and its admin signs in; a note otherwise.
kc_start() {
  KC_OK=0
  if [ -z "$(setting LAKE_KEYCLOAK_ADMIN_PASSWORD)" ]; then
    printf 'note  Keycloak: LAKE_KEYCLOAK_ADMIN_PASSWORD is not set (dev/bootstrap.sh --write); Keycloak users skipped\n'
    return
  fi
  if [ "$(http_code "$KC_URL/realms/accounts/.well-known/openid-configuration")" != 200 ]; then
    printf 'note  Keycloak at %s does not answer (dev/up.sh starts it; dev/status.sh); Keycloak users skipped\n' "$KC_URL"
    return
  fi
  if ! kc_login; then
    warn "Keycloak: its bootstrap admin cannot sign in (LAKE_KEYCLOAK_ADMIN_PASSWORD differs from Keycloak's first start?); Keycloak users skipped"
    return
  fi
  KC_OK=1
}

# Id of user USERNAME in REALM (empty when none).
kc_user_id() {
  kc GET "/$1/users?username=$(uri "$2")&exact=true"
  jq -r --arg u "$2" '[.[]? | select(.username == $u)][0].id // empty' "$BODY" 2> /dev/null || true
}

# Id of the Organization of ACCOUNT (empty when none).
kc_org_id() {
  kc GET "/accounts/organizations?search=$(uri "$1")&exact=true"
  jq -r --arg a "$1" '[.[]? | select(.alias == $a or .name == $a)][0].id // empty' "$BODY" 2> /dev/null || true
}

kc_ensure_org() {
  local account=$1 id
  id=$(kc_org_id "$account")
  if [ -z "$id" ]; then
    kc POST /accounts/organizations "$(jq -n --arg a "$account" \
      '{name: $a, alias: $a, enabled: true, domains: [{name: "\($a).lake.example"}]}')"
    case "$KC_STATUS" in 201 | 409) ;; *) warn "Organization $account: HTTP $KC_STATUS $(kc_reason)"; return ;; esac
    id=$(kc_org_id "$account")
  fi
  if [ -n "$id" ]; then ok "Keycloak: Organization $account"; else warn "Organization $account: not found after create"; fi
}

# kc_ensure_user REALM USERNAME EMAIL FIRST LAST -> KC_UID. Creates or
# updates the user (verified, enabled, no required action) and sets its
# password to LAKE_DEV_PERSONA_PASSWORD.
kc_ensure_user() {
  local realm=$1 username=$2 email=$3 first=$4 last=$5 profile
  profile=$(jq -n --arg u "$username" --arg e "$email" --arg f "$first" --arg l "$last" \
    '{username: $u, email: $e, firstName: $f, lastName: $l, emailVerified: true, enabled: true, requiredActions: []}')
  KC_UID=$(kc_user_id "$realm" "$username")
  if [ -z "$KC_UID" ]; then
    kc POST "/$realm/users" "$profile"
    case "$KC_STATUS" in 201 | 409) ;; *) warn "Keycloak user $email ($realm): HTTP $KC_STATUS $(kc_reason)"; return 1 ;; esac
    KC_UID=$(kc_user_id "$realm" "$username")
    [ -n "$KC_UID" ] || { warn "Keycloak user $email ($realm): not found after create"; return 1; }
  else
    kc PUT "/$realm/users/$KC_UID" "$profile"
    [ "$KC_STATUS" = 204 ] || warn "Keycloak user $email ($realm): update HTTP $KC_STATUS $(kc_reason)"
  fi
  printf '%s' "$(setting LAKE_DEV_PERSONA_PASSWORD)" > "$KC_SECRET"
  jq -n --rawfile pw "$KC_SECRET" '{type: "password", value: $pw, temporary: false}' > "$KC_IN"
  : > "$KC_SECRET"
  kc PUT "/$realm/users/$KC_UID/reset-password" "@$KC_IN"
  : > "$KC_IN"
  [ "$KC_STATUS" = 204 ] || { warn "Keycloak user $email ($realm): password HTTP $KC_STATUS $(kc_reason)"; return 1; }
}

kc_join_org() {
  local account=$1 email=$2 org
  org=$(kc_org_id "$account")
  [ -n "$org" ] || { warn "Keycloak: no Organization $account for $email"; return; }
  kc POST "/accounts/organizations/$org/members" "\"$KC_UID\""
  case "$KC_STATUS" in 201 | 204 | 409) ;; *) warn "Keycloak: $email into Organization $account: HTTP $KC_STATUS $(kc_reason)" ;; esac
}

# --- directory -----------------------------------------------------------------

# dir_email TOKEN NAME EMAIL: user NAME of the token's account exists with
# EMAIL as its primary email.
dir_email() {
  local token=$1 name=$2 email=$3 id have
  api "$token" GET "/api/2.0/preview/scim/v2/Users?filter=$(uri "userName eq \"$name\"")"
  id=$(jq -r '.Resources[0].id // empty' "$BODY")
  have=$(jq -r '[.Resources[0].emails[]?.value][0] // ""' "$BODY")
  if [ -z "$id" ]; then
    api "$token" POST /api/2.0/preview/scim/v2/Users "$(jq -n --arg n "$name" --arg e "$email" \
      '{schemas: ["urn:ietf:params:scim:schemas:core:2.0:User"], userName: $n, displayName: $n, emails: [{value: $e, primary: true}]}')"
    done_or_exists || { warn "directory user $name ($email): HTTP $STATUS $(reason)"; return 1; }
  elif [ "$have" != "$email" ]; then
    api "$token" PATCH "/api/2.0/preview/scim/v2/Users/$id" "$(jq -n --arg e "$email" \
      '{schemas: ["urn:ietf:params:scim:api:messages:2.0:PatchOp"], Operations: [{op: "replace", path: "emails", value: [{value: $e, primary: true}]}]}')"
    [ "$STATUS" = 200 ] || { warn "directory user $name: email HTTP $STATUS $(reason)"; return 1; }
  fi
}

# Dev token acting for persona P in its account (account level): the dev
# account's admin, or a tenant's own first admin.
account_admin_token() {
  local p=$1 account
  account=$(jq -r '.account // ""' <<< "$p")
  if [ -n "$account" ]; then dev_token "$(persona_name "$p")" "$account" ""; else printf '%s' "$ADMIN_TOKEN"; fi
}

# --- seeding and checks ------------------------------------------------------------

seed_identity() {
  local p email zone name account
  printf '\n== identity (Keycloak %s, directory emails)\n' "$KC_URL"
  kc_start
  if [ "$KC_OK" = 1 ]; then
    for account in $(email_personas | while IFS= read -r p; do
      [ "$(jq -r .zone <<< "$p")" = platform ] || persona_account "$p"; echo; done | sort -u); do
      kc_ensure_org "$account"
    done
  fi
  while IFS= read -r p; do
    email=$(jq -r .email <<< "$p")
    zone=$(jq -r .zone <<< "$p")
    name=$(persona_name "$p")
    if [ "$zone" = platform ]; then
      if [ "$KC_OK" = 1 ] && kc_ensure_user staff "$name" "$email" "$name" staff; then
        ok "Keycloak: staff user $name ($email)"
      fi
      continue
    fi
    account=$(persona_account "$p")
    # Keycloak first: the metastore then finds the user and sends no invitation.
    if [ "$KC_OK" = 1 ] && kc_ensure_user accounts "$email" "$email" "$name" "$account"; then
      kc_join_org "$account" "$email"
    fi
    dir_email "$(account_admin_token "$p")" "$name" "$email" && ok "$email: directory user $name in $account"
  done < <(email_personas)
}

check_identity() {
  local p email zone name account uid org got
  printf '\n== identity checks\n'
  kc_start
  while IFS= read -r p; do
    email=$(jq -r .email <<< "$p")
    zone=$(jq -r .zone <<< "$p")
    name=$(persona_name "$p")
    got=""
    if [ "$KC_OK" = 1 ]; then
      if [ "$zone" = platform ]; then uid=$(kc_user_id staff "$name"); else uid=$(kc_user_id accounts "$email"); fi
      if [ -z "$uid" ]; then
        got="no Keycloak user"
      else
        kc GET "/$([ "$zone" = platform ] && echo staff || echo accounts)/users/$uid"
        [ "$(jq -r '.enabled and .emailVerified' "$BODY" 2> /dev/null || true)" = true ] || got="Keycloak user not enabled and verified"
        if [ -z "$got" ] && [ "$zone" != platform ]; then
          org=$(kc_org_id "$(persona_account "$p")")
          kc GET "/accounts/organizations/${org:-none}/members/$uid"
          [ "$KC_STATUS" = 200 ] || got="not a member of Organization $(persona_account "$p")"
        fi
      fi
    fi
    if [ -z "$got" ] && [ "$zone" != platform ]; then
      api "$(account_admin_token "$p")" GET "/api/2.0/preview/scim/v2/Users?filter=$(uri "userName eq \"$name\"")"
      [ "$(jq -r '[.Resources[0].emails[]?.value][0] // ""' "$BODY")" = "$email" ] || got="directory user $name lacks the email"
    fi
    if [ -z "$got" ]; then
      printf 'PASS  %-30s %s\n' "$email" "$([ "$KC_OK" = 1 ] && echo "Keycloak and directory" || echo "directory (Keycloak skipped)")"
    else
      printf 'FAIL  %-30s %s\n' "$email" "$got"
      FAILS=$((FAILS + 1))
    fi
  done < <(email_personas)
}

# The sign-in table: console, email, role. Never a password.
print_personas() {
  printf '\n== dev personas: sign in with SSO on the console host\n'
  printf '%-10s %-32s %s\n' CONSOLE EMAIL ROLE
  jq -r '.personas[] | select(.signIn != false and (.email // "") != "")
    | [.zone, .email, .role] | @tsv' "$PERSONAS" |
    while IFS="$(printf '\t')" read -r zone email role; do
      printf '%-10s %-32s %s\n' "$zone" "$email" "$role"
    done
  printf 'password: LAKE_DEV_PERSONA_PASSWORD in .env (not shown); invitation mail: http://localhost:%s\n' "$MAILPIT_UI_PORT"
}
