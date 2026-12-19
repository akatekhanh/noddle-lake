#!/usr/bin/env bash
# Brings an existing dev control-plane volume to the roles a fresh one gets
# from dev/postgres-init.sql (ADR-036 default; DB1): creates or updates
# lake_owner, lake_migrator, lake_app, lake_scheduler, lake_platform,
# lake_purger, openfga_owner and keycloak_owner, gives the logins LOGIN with
# their .env passwords
# (LAKE_PG_{MIGRATOR,APP,SCHEDULER,PLATFORM,PURGER,OPENFGA,KEYCLOAK}_PASSWORD;
# dev/bootstrap.sh --write generates missing ones), creates database
# keycloak (ADR-016) when missing, hands every metastore* database and its
# objects to lake_owner, database openfga and its objects to openfga_owner
# and database keycloak and its objects to keycloak_owner, gives lake_purger
# its grants and policies where migration 0033 is applied
# (lake_purger_cover()), and points OpenFGA at openfga_owner
# (LAKE_OPENFGA_DATASTORE_URI in .env).
# Idempotent.
#
#   dev/db-roles.sh [--check]
#
#   --check   report what would change; change nothing
#
# Back up first (dev/backup.sh), and stop the metastores (dev/down.sh):
# ownership changes wait for their open transactions. Afterwards recreate
# OpenFGA (docker compose ... up -d openfga) and run dev/up.sh, which then
# starts the metastores with the service logins. Runs psql inside the
# postgres container as the superuser (local socket). Prints no setting
# value; passwords reach psql through the environment of `docker exec`.
set -eu
. "$(dirname "$0")/lib/common.sh"
load_env

CHECK=0
for arg in "$@"; do
  case "$arg" in
    --check) CHECK=1 ;;
    -h | --help) sed -n '2,26p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) die "unknown argument $arg (see dev/db-roles.sh --help)" ;;
  esac
done

SUPERUSER=lake # POSTGRES_USER of dev/compose.yaml
# LAKE_PG_CONTAINER (environment or .env) names another container.
CID=$(setting LAKE_PG_CONTAINER)
[ -n "$CID" ] || CID=$("${COMPOSE[@]}" ps -q postgres 2> /dev/null || true)
[ -n "$CID" ] || die "the postgres service is not running (dev/up.sh)"

su_psql() { docker exec -i "$CID" psql -X -q -v ON_ERROR_STOP=1 -U "$SUPERUSER" "$@"; }
su_value() { su_psql -At -d "${2:-postgres}" -c "$1"; }

ROLES="lake_owner lake_migrator lake_app lake_scheduler lake_platform lake_purger openfga_owner keycloak_owner"
PASSWORD_KEYS="LAKE_PG_MIGRATOR_PASSWORD LAKE_PG_APP_PASSWORD LAKE_PG_SCHEDULER_PASSWORD
LAKE_PG_PLATFORM_PASSWORD LAKE_PG_PURGER_PASSWORD LAKE_PG_OPENFGA_PASSWORD LAKE_PG_KEYCLOAK_PASSWORD"
DBS=$(su_value "SELECT datname FROM pg_database WHERE datname ~ '^metastore(_[a-z0-9_]+)?\$' AND datallowconn ORDER BY 1")
for db in $DBS openfga keycloak; do
  # Plain identifiers only (they are interpolated into \connect).
  case "$db" in *[!a-z0-9_]*) die "unexpected database name" ;; esac
done

# Objects of the schemas public and platform in database $1 not owned by $2.
foreign_objects() {
  su_value "SELECT (SELECT count(*) FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
      WHERE n.nspname IN ('public', 'platform') AND c.relkind IN ('r', 'p', 'v', 'm', 'f', 'S')
        AND c.relowner::regrole::text <> '$2')
    + (SELECT count(*) FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace
      WHERE n.nspname IN ('public', 'platform') AND p.proowner::regrole::text <> '$2')" "$1"
}

step "control-plane roles ($([ "$CHECK" = 1 ] && echo check || echo apply))"
for role in $ROLES; do
  state=$(su_value "SELECT CASE WHEN rolcanlogin THEN 'login' ELSE 'nologin' END
    || CASE WHEN rolsuper OR rolbypassrls THEN ' PRIVILEGED' ELSE '' END
    FROM pg_roles WHERE rolname = '$role'")
  say "$role: ${state:-missing}"
done
for key in $PASSWORD_KEYS; do
  say "$key in .env: $([ -n "$(setting "$key")" ] && echo yes || echo no)"
done
for db in $DBS; do
  owner=$(su_value "SELECT datdba::regrole FROM pg_database WHERE datname = '$db'")
  migrated=none
  if [ "$(su_value "SELECT to_regclass('_sqlx_migrations') IS NOT NULL" "$db")" = t ]; then
    migrated=$(su_value "SELECT coalesce(max(version)::text, 'none') FROM _sqlx_migrations" "$db")
  fi
  say "database $db: owner $owner, migration $migrated, objects not owned by lake_owner: $(foreign_objects "$db" lake_owner)"
done
say "database openfga: owner $(su_value "SELECT datdba::regrole FROM pg_database WHERE datname = 'openfga'")"
say "database keycloak: owner $(su_value "SELECT datdba::regrole FROM pg_database WHERE datname = 'keycloak'")"
say "LAKE_OPENFGA_DATASTORE_URI in .env: $([ -n "$(setting LAKE_OPENFGA_DATASTORE_URI)" ] && echo yes || echo no)"
if [ "$CHECK" = 1 ]; then
  say "check only: nothing changed"
  exit 0
fi

for key in $PASSWORD_KEYS; do
  [ -n "$(setting "$key")" ] || die "$key is not set in .env (dev/bootstrap.sh --write generates it)"
done

step "roles, logins and database owners (dev/postgres-init.sql)"
LAKE_PG_MIGRATOR_PASSWORD=$(setting LAKE_PG_MIGRATOR_PASSWORD) \
  LAKE_PG_APP_PASSWORD=$(setting LAKE_PG_APP_PASSWORD) \
  LAKE_PG_SCHEDULER_PASSWORD=$(setting LAKE_PG_SCHEDULER_PASSWORD) \
  LAKE_PG_PLATFORM_PASSWORD=$(setting LAKE_PG_PLATFORM_PASSWORD) \
  LAKE_PG_PURGER_PASSWORD=$(setting LAKE_PG_PURGER_PASSWORD) \
  LAKE_PG_OPENFGA_PASSWORD=$(setting LAKE_PG_OPENFGA_PASSWORD) \
  LAKE_PG_KEYCLOAK_PASSWORD=$(setting LAKE_PG_KEYCLOAK_PASSWORD) \
  docker exec -i -e LAKE_PG_MIGRATOR_PASSWORD -e LAKE_PG_APP_PASSWORD -e LAKE_PG_SCHEDULER_PASSWORD \
  -e LAKE_PG_PLATFORM_PASSWORD -e LAKE_PG_PURGER_PASSWORD -e LAKE_PG_OPENFGA_PASSWORD \
  -e LAKE_PG_KEYCLOAK_PASSWORD "$CID" \
  psql -X -q -v ON_ERROR_STOP=1 -U "$SUPERUSER" -d postgres < "$ROOT/dev/postgres-init.sql"

step "objects -> lake_owner (metastore databases), openfga_owner (openfga), keycloak_owner (keycloak)"
# One psql session: \connect to each database, then the adopt block.
{
  for db in $DBS; do
    printf '\\connect %s\n\\set owner lake_owner\n' "$db"
    cat "$ROOT/dev/db-adopt.sql"
  done
  printf '\\connect openfga\n\\set owner openfga_owner\n'
  cat "$ROOT/dev/db-adopt.sql"
  printf '\\connect keycloak\n\\set owner keycloak_owner\n'
  cat "$ROOT/dev/db-adopt.sql"
} | su_psql -d postgres
for db in $DBS; do
  say "$db: objects not owned by lake_owner: $(foreign_objects "$db" lake_owner)"
done
say "openfga: objects not owned by openfga_owner: $(foreign_objects openfga openfga_owner)"
say "keycloak: objects not owned by keycloak_owner: $(foreign_objects keycloak keycloak_owner)"

step "lake_purger grants and policies (migration 0033, lake_purger_cover())"
for db in $DBS; do
  if [ "$(su_value "SELECT to_regprocedure('lake_purger_cover()') IS NOT NULL" "$db")" = t ]; then
    say "$db: tables covered for lake_purger: $(su_value "SELECT lake_purger_cover()" "$db")"
  else
    say "$db: migration 0033 not applied yet (the metastore runs lake_purger_cover() when it migrates)"
  fi
done

step "OpenFGA datastore login (.env)"
# Percent-encodes $1 for the user-info part of a URL.
urlencode() {
  local s=$1 out="" c i
  for ((i = 0; i < ${#s}; i++)); do
    c=${s:i:1}
    case "$c" in [A-Za-z0-9._~-]) out="$out$c" ;; *) out="$out$(printf '%%%02X' "'$c")" ;; esac
  done
  printf '%s' "$out"
}
uri="postgres://openfga_owner:$(urlencode "$(setting LAKE_PG_OPENFGA_PASSWORD)")@postgres:5432/openfga?sslmode=disable"
tmp=$(mktemp "$ROOT/.env.XXXXXX")
grep -v '^LAKE_OPENFGA_DATASTORE_URI=' "$ROOT/.env" > "$tmp" || true
printf 'LAKE_OPENFGA_DATASTORE_URI=%s\n' "$uri" >> "$tmp"
chmod "$(stat -f '%Lp' "$ROOT/.env" 2> /dev/null || stat -c '%a' "$ROOT/.env")" "$tmp"
mv "$tmp" "$ROOT/.env"
unset uri
say "LAKE_OPENFGA_DATASTORE_URI written (openfga_owner)"

step "next"
say "recreate OpenFGA on its own login: docker compose -f dev/compose.yaml --env-file .env up -d openfga-migrate openfga"
say "start Keycloak on its own login: docker compose -f dev/compose.yaml --env-file .env up -d keycloak mailpit"
say "start the stack on the service logins: dev/up.sh (the metastore log shows no ADR-036 fallback warning)"
