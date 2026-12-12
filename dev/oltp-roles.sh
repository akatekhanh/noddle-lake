#!/usr/bin/env bash
# Brings an existing dev OLTP volume to the roles a fresh one gets from
# dev/oltp-init.sql (ADR-037 default): creates or updates lake_oltp_admin (no
# superuser; CREATEDB, CREATEROLE, REPLICATION; password LAKE_OLTP_PASSWORD),
# gives it ADMIN on the logins and groups made before it existed, and hands
# it every db_* database and the objects in them the bootstrap superuser
# owns. Idempotent. Hardening the databases themselves is a separate step:
# lake-oltp-reconcile (run it after this script).
#
#   dev/oltp-roles.sh [--check]
#
#   --check   report what would change; change nothing
#
# Runs psql inside the oltp container as the superuser (local socket). Back
# up first (dev/backup.sh --oltp). Prints no setting value; the password
# reaches psql through the environment of `docker exec`, not its arguments.
set -eu
. "$(dirname "$0")/lib/common.sh"
load_env

CHECK=0
for arg in "$@"; do
  case "$arg" in
    --check) CHECK=1 ;;
    -h | --help) sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) die "unknown argument $arg (see dev/oltp-roles.sh --help)" ;;
  esac
done

SUPERUSER=oltp_admin   # POSTGRES_USER of dev/compose.yaml
# LAKE_OLTP_CONTAINER (environment or .env) names another container.
CID=$(setting LAKE_OLTP_CONTAINER)
[ -n "$CID" ] || CID=$("${COMPOSE[@]}" ps -q oltp 2> /dev/null || true)
[ -n "$CID" ] || die "the oltp service is not running (dev/up.sh)"

su_psql() { docker exec -i "$CID" psql -X -q -v ON_ERROR_STOP=1 -U "$SUPERUSER" "$@"; }
su_value() { su_psql -At -d postgres -c "$1"; }

ADMIN_EXISTS=$(su_value "SELECT count(*) FROM pg_roles WHERE rolname = 'lake_oltp_admin'")
step "OLTP roles ($( [ "$CHECK" = 1 ] && echo check || echo apply ))"
say "lake_oltp_admin exists: $([ "$ADMIN_EXISTS" = 1 ] && echo yes || echo no)"
say "db_* databases: $(su_value "SELECT count(*) FROM pg_database WHERE datname LIKE 'db\_%'")"
say "  owned by $SUPERUSER: $(su_value "SELECT count(*) FROM pg_database d JOIN pg_roles r ON r.oid = d.datdba WHERE d.datname LIKE 'db\_%' AND r.rolname = current_user")"
say "  stopped (no connections; their objects are handed over later): $(su_value "SELECT count(*) FROM pg_database WHERE datname LIKE 'db\_%' AND NOT datallowconn")"
say "nl_* logins and db_* groups without ADMIN for lake_oltp_admin: $(su_value "SELECT count(*) FROM pg_roles r WHERE (r.rolname LIKE 'nl\_%' OR r.rolname ~ '^db_[a-z0-9_]+_(owner|rw|ro)$') AND NOT r.rolsuper AND NOT EXISTS (SELECT 1 FROM pg_auth_members m JOIN pg_roles a ON a.oid = m.member WHERE m.roleid = r.oid AND a.rolname = 'lake_oltp_admin' AND m.admin_option)")"
if [ "$CHECK" = 1 ]; then
  say "check only: nothing changed"
  exit 0
fi

PASSWORD=$(setting LAKE_OLTP_PASSWORD)
[ -n "$PASSWORD" ] || die "LAKE_OLTP_PASSWORD is not set in .env"

step "lake_oltp_admin and role memberships"
LAKE_OLTP_ADMIN_PASSWORD="$PASSWORD" docker exec -i -e LAKE_OLTP_ADMIN_PASSWORD "$CID" \
  psql -X -q -v ON_ERROR_STOP=1 -U "$SUPERUSER" -d postgres < "$ROOT/dev/oltp-init.sql"
unset PASSWORD

step "databases owned by $SUPERUSER -> lake_oltp_admin"
su_psql -d postgres <<'SQL'
SELECT format('ALTER DATABASE %I OWNER TO lake_oltp_admin', d.datname)
FROM pg_database d JOIN pg_roles r ON r.oid = d.datdba
WHERE d.datname LIKE 'db\_%' AND r.rolname = current_user \gexec
SQL

step "objects owned by $SUPERUSER inside each database -> lake_oltp_admin"
DBS=$(su_value "SELECT datname FROM pg_database WHERE datname LIKE 'db\_%' AND datallowconn ORDER BY 1")
COUNT=0
for db in $DBS; do
  # Names are plain identifiers (db_<hex>); refuse anything else.
  case "$db" in *[!a-z0-9_]*) die "unexpected database name" ;; esac
  COUNT=$((COUNT + 1))
done
# One psql session: \connect to each database, then the adopt block.
{
  for db in $DBS; do
    printf '\\connect %s\n' "$db"
    cat "$ROOT/dev/oltp-adopt.sql"
  done
} | su_psql -d postgres
say "$COUNT databases checked"

step "next"
say "harden the databases: lake-oltp-reconcile (dry run first, then --apply)"
