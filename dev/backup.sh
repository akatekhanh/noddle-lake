#!/usr/bin/env bash
# Dev backups (DB11; ADR-040 stand-in until packaging, ADR-017): pg_dump of
# the control-plane databases, and optionally the OLTP cluster, into
# .local/backups/, each verified with `pg_restore --list`. Take one before
# any migration, role change, reset or bulk delete on the dev stack.
#
#   dev/backup.sh [--label NAME] [--oltp | --oltp-only] [--database NAME]...
#
#   --label NAME     file prefix (default manual): letters, digits, . _ -
#   --oltp           also dump the OLTP cluster: its roles and grants
#                    (pg_dumpall --globals-only) and every db_* database
#   --oltp-only      the OLTP cluster only
#   --database NAME  a control-plane database to dump instead of the
#                    defaults (metastore, openfga); repeatable
#
# Files: .local/backups/<label>-<UTC timestamp>-<database>.dump (custom
# format; restore with pg_restore), -oltp-<db>.dump and -oltp-globals.sql,
# mode 600 (the globals file holds password hashes). Dumps run inside the
# containers through `docker exec` as their superusers; no setting value is
# read or printed. Prints the path of every file it wrote.
set -euo pipefail
. "$(dirname "$0")/lib/common.sh"
load_env

LABEL=manual
CONTROL=1
OLTP=0
DATABASES=""
while [ $# -gt 0 ]; do
  case "$1" in
    --label) [ $# -ge 2 ] || die "--label needs a name"; LABEL=$2; shift ;;
    --oltp) OLTP=1 ;;
    --oltp-only) OLTP=1; CONTROL=0 ;;
    --database) [ $# -ge 2 ] || die "--database needs a name"; DATABASES="$DATABASES $2"; shift ;;
    -h | --help) sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) die "unknown argument $1 (see dev/backup.sh --help)" ;;
  esac
  shift
done
case "$LABEL" in '' | *[!A-Za-z0-9._-]*) die "--label: letters, digits, . _ - only" ;; esac
[ -n "$DATABASES" ] || DATABASES="metastore openfga"
for db in $DATABASES; do
  case "$db" in '' | *[!a-z0-9_]*) die "--database: a plain lowercase name" ;; esac
done

# Superusers of dev/compose.yaml (POSTGRES_USER); LAKE_PG_CONTAINER and
# LAKE_OLTP_CONTAINER name other containers.
PG_SUPERUSER=lake
OLTP_SUPERUSER=oltp_admin
container() {
  local named
  named=$(setting "$1")
  if [ -n "$named" ]; then printf '%s' "$named"; return; fi
  "${COMPOSE[@]}" ps -q "$2" 2> /dev/null || true
}

OUT_DIR="$ROOT/.local/backups"
mkdir -p "$OUT_DIR"
umask 077
STAMP=$(date -u +%Y%m%dT%H%M%SZ)
PREFIX="$OUT_DIR/$LABEL-$STAMP"
# Bash 3.2 (macOS): plain strings, no arrays under set -u.
WROTE=""
COUNT=0
FAILED=0

wrote() {
  WROTE="$WROTE$1
"
  COUNT=$((COUNT + 1))
}

# $1 container, $2 superuser, $3 database, $4 output file.
dump_one() {
  local cid=$1 user=$2 db=$3 out=$4 listing entries
  if ! docker exec "$cid" pg_dump -U "$user" -d "$db" --format=custom > "$out"; then
    say "FAILED  $db: pg_dump"
    rm -f "$out"
    FAILED=$((FAILED + 1))
    return
  fi
  # The archive must list: pg_restore reads its table of contents.
  if ! listing=$(docker exec -i "$cid" pg_restore --list < "$out"); then
    say "FAILED  $db: pg_restore --list"
    rm -f "$out"
    FAILED=$((FAILED + 1))
    return
  fi
  entries=$(printf '%s\n' "$listing" | grep -cv '^;' || true)
  wrote "$out"
  say "ok      $db ($entries entries, $(du -h "$out" | cut -f1 | tr -d ' '))"
}

if [ "$CONTROL" = 1 ]; then
  step "control plane (postgres)"
  PG_CID=$(container LAKE_PG_CONTAINER postgres)
  [ -n "$PG_CID" ] || die "the postgres service is not running (dev/up.sh)"
  for db in $DATABASES; do
    dump_one "$PG_CID" "$PG_SUPERUSER" "$db" "$PREFIX-$db.dump"
  done
fi

if [ "$OLTP" = 1 ]; then
  step "OLTP cluster"
  OLTP_CID=$(container LAKE_OLTP_CONTAINER oltp)
  [ -n "$OLTP_CID" ] || die "the oltp service is not running (dev/up.sh)"
  GLOBALS="$PREFIX-oltp-globals.sql"
  if docker exec "$OLTP_CID" pg_dumpall -U "$OLTP_SUPERUSER" --globals-only > "$GLOBALS" &&
    grep -q '^CREATE ROLE' "$GLOBALS"; then
    wrote "$GLOBALS"
    say "ok      roles and grants ($(grep -c '^CREATE ROLE' "$GLOBALS") roles)"
  else
    say "FAILED  roles and grants: pg_dumpall --globals-only"
    FAILED=$((FAILED + 1))
  fi
  OLTP_DBS=$(docker exec "$OLTP_CID" psql -X -At -U "$OLTP_SUPERUSER" -d postgres \
    -c "SELECT datname FROM pg_database WHERE datname LIKE 'db\_%' AND datallowconn ORDER BY 1")
  STOPPED=$(docker exec "$OLTP_CID" psql -X -At -U "$OLTP_SUPERUSER" -d postgres \
    -c "SELECT count(*) FROM pg_database WHERE datname LIKE 'db\_%' AND NOT datallowconn")
  for db in $OLTP_DBS; do
    case "$db" in *[!a-z0-9_]*) continue ;; esac
    dump_one "$OLTP_CID" "$OLTP_SUPERUSER" "$db" "$PREFIX-oltp-$db.dump"
  done
  [ "$STOPPED" = 0 ] || say "skipped $STOPPED stopped db_* databases (they accept no connections)"
fi

step "files"
printf '%s' "$WROTE"
if [ "$FAILED" -gt 0 ]; then
  die "$FAILED dump(s) failed; do not rely on this backup"
fi
say "$COUNT files, all verified"
