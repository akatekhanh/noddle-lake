#!/usr/bin/env bash
# Lists, and on request removes, the junk the dev and e2e suites leave in the
# dev stack (ADR-039, DB4). A dry run by default: read-only SELECTs only.
#
#   dev/purge-accounts.sh [--apply] [--apply-instances]
#
# Section 1, fixture accounts: accounts whose name the suites generate,
#   <aq|pb|pc|pe|ph|ps>-<desktop|mobile>-<base36> and review-outbox-<10 hex>,
#   with their rows per account and per table. Accounts dev, acme and
#   qa-tenant, and any account whose name is not a fixture name, are never
#   touched; they are listed as kept.
#   --apply  backs up (dev/backup.sh --label purge-accounts), then purges each
#            fixture account through the metastore's own purge path
#            (lake-purge: lake_purger under row-level security, OpenFGA,
#            managed storage, a verified report in the platform audit log).
#            Needs migration 0033 (start the metastore once) and the
#            lake_purger login (dev/db-roles.sh).
#
# Section 2, fixture database instances in the dev account's default
#   workspace: <acl|b|d|db|grp|o|rv>_<10 hex>, with their synced tables and
#   change feeds.
#   --apply-instances  backs up (dev/backup.sh --label purge-instances --oltp),
#            then deletes each instance's synced tables and change feeds and
#            the instance through the API (deleteDatabaseInstance, as its
#            owner); the metastore must be running (dev/up.sh).
#
# Prints names and counts only, never a setting value.
set -euo pipefail
. "$(dirname "$0")/lib/common.sh"
. "$(dirname "$0")/lib/procs.sh"
load_env
ports

APPLY=0
APPLY_INSTANCES=0
for arg in "$@"; do
  case "$arg" in
    --apply) APPLY=1 ;;
    --apply-instances) APPLY_INSTANCES=1 ;;
    -h | --help) sed -n '2,27p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) die "unknown argument $arg (see dev/purge-accounts.sh --help)" ;;
  esac
done

# The same rules as the metastore (domain/platform_ops/purge.rs is_dev_fixture).
FIXTURE_ACCOUNT_RE='^((aq|pb|pc|pe|ph|ps)-(desktop|mobile)-[a-z0-9]+|review-outbox-[0-9a-f]{10})$'
FIXTURE_INSTANCE_RE='^(acl|b|d|db|grp|o|rv)_[0-9a-f]{10}$'
PROTECTED="dev acme qa-tenant"

CID=$(setting LAKE_PG_CONTAINER)
[ -n "$CID" ] || CID=$("${COMPOSE[@]}" ps -q postgres 2> /dev/null || true)
[ -n "$CID" ] || die "the postgres service is not running (dev/up.sh)"

# Read-only psql as the superuser (local socket): every transaction is READ ONLY.
ro_psql() {
  docker exec -i -e PGOPTIONS='-c default_transaction_read_only=on' "$CID" \
    psql -X -q -v ON_ERROR_STOP=1 -U lake -d metastore -At -F ' | ' "$@"
}

is_protected() {
  local p
  for p in $PROTECTED; do [ "$1" = "$p" ] && return 0; done
  return 1
}

is_fixture_account() {
  is_protected "$1" && return 1
  printf '%s\n' "$1" | grep -Eq "$FIXTURE_ACCOUNT_RE"
}

FIXTURES_SQL="SELECT id FROM accounts WHERE name ~ '$FIXTURE_ACCOUNT_RE' AND name NOT IN ('dev', 'acme', 'qa-tenant')"

# One UNION ALL over every public table with account_id: rows per table and account.
rows_sql() {
  local tables t sql=""
  tables=$(ro_psql -c "SELECT c.relname FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
    JOIN pg_attribute a ON a.attrelid = c.oid AND a.attname = 'account_id' AND NOT a.attisdropped
    WHERE n.nspname = 'public' AND c.relkind IN ('r', 'p') AND NOT c.relispartition ORDER BY 1")
  for t in $tables; do
    case "$t" in *[!a-z0-9_]*) die "unexpected table name" ;; esac
    [ -z "$sql" ] || sql="$sql UNION ALL "
    sql="$sql SELECT '$t' AS t, account_id, count(*) AS n FROM $t WHERE account_id IN ($FIXTURES_SQL) GROUP BY 2"
  done
  printf '%s' "$sql"
}

section_accounts() {
  local rows
  step "1. fixture accounts (dry run: read-only)"
  rows=$(rows_sql)
  say "accounts by kind (name | count | modes | without store | sharing a store):"
  ro_psql -c "SELECT regexp_replace(a.name, '^(review-outbox|[a-z]+-[a-z]+)-.*', '\1'), count(*),
      string_agg(DISTINCT a.deployment_mode, ','),
      count(*) FILTER (WHERE a.fga_store IS NULL),
      count(*) FILTER (WHERE EXISTS (SELECT 1 FROM accounts o WHERE o.fga_store = a.fga_store AND o.id <> a.id))
    FROM accounts a WHERE a.id IN ($FIXTURES_SQL) GROUP BY 1 ORDER BY 1"
  say ""
  say "rows per account (name | mode | status | rows):"
  ro_psql -c "WITH r AS ($rows) SELECT a.name, a.deployment_mode, a.status, coalesce(sum(r.n), 0)
    FROM accounts a LEFT JOIN r ON r.account_id = a.id WHERE a.id IN ($FIXTURES_SQL)
    GROUP BY a.name, a.deployment_mode, a.status ORDER BY 1"
  say ""
  say "rows per table (table | rows | accounts):"
  ro_psql -c "WITH r AS ($rows) SELECT t, sum(n), count(DISTINCT account_id) FROM r GROUP BY t ORDER BY 1"
  ro_psql -c "SELECT 'kept (platform plane): usage records ' || count(*) FROM platform.usage_records
    WHERE account_id IN ($FIXTURES_SQL)"
  say ""
  say "fixture accounts: $(ro_psql -c "SELECT count(*) FROM ($FIXTURES_SQL) f")"
  say "kept, never touched: $(ro_psql -c "SELECT string_agg(name, ', ' ORDER BY name) FROM accounts
    WHERE id NOT IN ($FIXTURES_SQL)")"
}

section_instances() {
  step "2. fixture database instances in the dev account's default workspace (dry run)"
  local where
  where="i.account_id = (SELECT id FROM accounts WHERE name = '$(dev_account_name)')
    AND i.workspace_id = (SELECT default_workspace_id FROM accounts WHERE name = '$(dev_account_name)')
    AND i.name ~ '$FIXTURE_INSTANCE_RE'"
  say "instances by prefix (prefix | state | count | synced tables | change feeds | owners):"
  ro_psql -c "SELECT split_part(i.name, '_', 1), i.state, count(*),
      sum((SELECT count(*) FROM synced_tables s WHERE s.instance_id = i.id)),
      sum((SELECT count(*) FROM change_feeds f WHERE f.instance_id = i.id)),
      count(DISTINCT i.owner)
    FROM database_instances i WHERE $where GROUP BY 1, 2 ORDER BY 1, 2"
  say "fixture instances: $(ro_psql -c "SELECT count(*) FROM database_instances i WHERE $where")"
  say "their catalogs: $(ro_psql -c "SELECT count(*) FROM catalogs c JOIN database_instances i
    ON i.id = c.database_instance_id WHERE $where")"
  say "other instances there (kept): $(ro_psql -c "SELECT count(*) FROM database_instances i
    WHERE i.account_id = (SELECT id FROM accounts WHERE name = '$(dev_account_name)')
      AND NOT (i.name ~ '$FIXTURE_INSTANCE_RE')")"
  INSTANCE_WHERE=$where
}

backup() {
  step "backup first"
  "$ROOT/dev/backup.sh" "$@" || die "the backup failed: nothing was changed"
}

apply_accounts() {
  local ids id name bin=$CARGO_TARGET_DIR/debug/lake-purge
  backup --label purge-accounts
  step "purge fixture accounts (lake-purge)"
  (cd "$ROOT" && cargo build -q -p lake-metastore --bin lake-purge) || die "building lake-purge failed"
  metastore_env saas
  ids=$(ro_psql -c "$FIXTURES_SQL ORDER BY 1")
  for id in $ids; do
    name=$(ro_psql -c "SELECT name FROM accounts WHERE id = '$id'")
    # Checked again here and again in lake-purge.
    if ! is_fixture_account "$name"; then
      say "skipped $name: not a fixture name"
      continue
    fi
    if env -i "${ENV_ARGS[@]}" "$bin" --account "$id" > "$LOG_DIR/purge-$id.json"; then
      say "purged  $name (report: .local/logs/purge-$id.json)"
    else
      say "FAILED  $name (re-run resumes it)"
    fi
  done
}

# $1 method, $2 path, $3 owner: the HTTP status.
api() {
  curl -s -o /dev/null -w '%{http_code}' -X "$1" -H "Authorization: Bearer dev:$3" \
    "http://127.0.0.1:$META_PORT/api$2"
}

apply_instances() {
  local line id name owner code
  port_open "$META_PORT" || die "the metastore is not running (dev/up.sh)"
  backup --label purge-instances --oltp
  step "delete fixture database instances (deleteDatabaseInstance)"
  while IFS='|' read -r kind id owner; do
    kind=${kind// /}; id=${id// /}; owner=${owner// /}
    code=$(api DELETE "/1.0/lake/$kind/$id" "$owner")
    [ "$code" = 200 ] || say "FAILED  $kind $id ($code)"
  done < <(ro_psql -c "SELECT 'synced-tables', s.id, s.created_by FROM synced_tables s
      JOIN database_instances i ON i.id = s.instance_id WHERE $INSTANCE_WHERE
    UNION ALL SELECT 'change-feeds', f.id, f.created_by FROM change_feeds f
      JOIN database_instances i ON i.id = f.instance_id WHERE $INSTANCE_WHERE")
  while IFS= read -r line; do
    name=${line%% | *}; owner=${line#* | }
    printf '%s\n' "$name" | grep -Eq "$FIXTURE_INSTANCE_RE" || continue
    code=$(api DELETE "/1.0/lake/database-instances/$name" "$owner")
    if [ "$code" = 200 ]; then say "deleted $name"; else say "FAILED  $name ($code)"; fi
  done < <(ro_psql -c "SELECT i.name, i.owner FROM database_instances i WHERE $INSTANCE_WHERE ORDER BY 1")
}

section_accounts
section_instances
if [ "$APPLY" = 0 ] && [ "$APPLY_INSTANCES" = 0 ]; then
  step "dry run: nothing changed (--apply, --apply-instances)"
  exit 0
fi
mkdir -p "$LOG_DIR"
[ "$APPLY" = 0 ] || apply_accounts
[ "$APPLY_INSTANCES" = 0 ] || apply_instances
