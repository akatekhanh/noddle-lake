#!/usr/bin/env bash
# Sign-in settings of the dev stack (ADR-016): Keycloak, Mailpit, the
# metastore's platform token keys and the web console's OIDC clients.
# Run by dev/bootstrap.sh.
#
#   dev/lib/auth-env.sh            name the settings missing from ./.env
#   dev/lib/auth-env.sh --write    add the missing ones to ./.env
#
# Never overwrites a value already set (an empty `KEY=` line counts as
# missing and is filled in place). Secrets are generated with openssl and
# never printed; only names are. The Keycloak realms import their client
# secrets once, at Keycloak's first start: change a secret here later and
# the realm keeps the old one (change it in Keycloak too, or drop database
# keycloak after a backup).
set -eu
. "$(dirname "$0")/common.sh"

WRITE=0
for arg in "$@"; do
  case "$arg" in
    --write) WRITE=1 ;;
    -h | --help) sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) die "unknown argument $arg" ;;
  esac
done
command -v openssl > /dev/null || die "openssl is required"

# Defaults that are not secrets.
DEFAULTS="LAKE_KEYCLOAK_PORT=8470
LAKE_MAILPIT_UI_PORT=8471
LAKE_MAILPIT_SMTP_PORT=8472
LAKE_KEYCLOAK_URL=http://localhost:8470
LAKE_KEYCLOAK_REALM=accounts
LAKE_KEYCLOAK_ADMIN_CLIENT_ID=lake-metastore
LAKE_AUTH_OIDC_ISSUER=http://localhost:8470/realms/accounts
LAKE_AUTH_OIDC_CLIENT_ID=lake-console
LAKE_AUTH_STAFF_OIDC_ISSUER=http://localhost:8470/realms/staff
LAKE_AUTH_STAFF_OIDC_CLIENT_ID=lake-platform-console"

# Secret name and the kind of value it gets.
SECRETS="LAKE_PG_KEYCLOAK_PASSWORD:password
LAKE_KEYCLOAK_ADMIN_PASSWORD:password
LAKE_KEYCLOAK_ADMIN_CLIENT_SECRET:password
LAKE_WEB_OIDC_CLIENT_SECRET:password
LAKE_WEB_STAFF_OIDC_CLIENT_SECRET:password
LAKE_DEV_PERSONA_PASSWORD:password
LAKE_WEB_SESSION_KEY:key32
LAKE_AUTH_SIGNING_KEY:es256
LAKE_AUTH_STAFF_SIGNING_KEY:es256"

# A fresh value of kind $1 (one line, no padding issues for .env).
generate() {
  case "$1" in
    password) openssl rand -hex 24 ;;
    key32) openssl rand -base64 32 | tr -d '\n' ;;
    # PKCS#8 DER of a P-256 key with its public key embedded (ring needs it).
    es256)
      openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 \
        -pkeyopt ec_param_enc:named_curve -outform DER 2> /dev/null | base64 | tr -d '\n'
      ;;
  esac
}

ENV_FILE="$ROOT/.env"
[ -f "$ENV_FILE" ] || die "no ./.env (cp .env.example .env first)"
load_env

MISSING=""
missing() { [ -z "$(setting "$1")" ]; }
while IFS= read -r line; do
  key=${line%%=*}
  missing "$key" && MISSING="$MISSING $key"
done <<< "$DEFAULTS"
while IFS= read -r line; do
  key=${line%%:*}
  missing "$key" && MISSING="$MISSING $key"
done <<< "$SECRETS"

if [ -z "$MISSING" ]; then
  say "sign-in settings: all set in .env"
  exit 0
fi
if [ "$WRITE" = 0 ]; then
  say "sign-in settings missing in .env (dev/bootstrap.sh --write adds them):$MISSING"
  exit 0
fi

# Rewrites .env with KEY=VALUE pairs from file $1 (an empty KEY= line is
# replaced in place, a missing key is appended); keeps the file mode.
merge() {
  local pairs=$1 tmp mode
  tmp=$(mktemp "$ROOT/.env.XXXXXX")
  mode=$(stat -f '%Lp' "$ENV_FILE" 2> /dev/null || stat -c '%a' "$ENV_FILE")
  awk -F= '
    NR == FNR { i = index($0, "="); want[substr($0, 1, i - 1)] = substr($0, i + 1); order[++n] = substr($0, 1, i - 1); next }
    {
      k = $1
      if ((k in want) && $0 == k "=") { print k "=" want[k]; done[k] = 1; next }
      print
    }
    END {
      header = 0
      for (j = 1; j <= n; j++) {
        k = order[j]
        if (k in done) continue
        if (!header) { print "# sign-in (ADR-016), added by dev/bootstrap.sh --write"; header = 1 }
        print k "=" want[k]
      }
    }' "$pairs" "$ENV_FILE" > "$tmp"
  chmod "$mode" "$tmp"
  mv "$tmp" "$ENV_FILE"
}

umask 077
mkdir -p "$ROOT/.local"
PAIRS=$(mktemp "$ROOT/.local/auth-env.XXXXXX")
trap 'rm -f "$PAIRS"' EXIT
while IFS= read -r line; do
  key=${line%%=*}
  missing "$key" && printf '%s\n' "$line" >> "$PAIRS"
done <<< "$DEFAULTS"
while IFS= read -r line; do
  key=${line%%:*}
  if missing "$key"; then
    value=$(generate "${line#*:}")
    [ -n "$value" ] || die "could not generate $key (openssl)"
    printf '%s=%s\n' "$key" "$value" >> "$PAIRS"
  fi
done <<< "$SECRETS"
merge "$PAIRS"
say "sign-in settings added to .env (values not shown):$MISSING"
