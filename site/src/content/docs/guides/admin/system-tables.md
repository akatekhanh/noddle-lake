---
title: System tables
description: The system catalog - the platform's own records (audit events, job runs) as read-only Iceberg tables - what each table holds, how fresh it is, and how to grant and query it.
---

System tables are the platform's own records published as ordinary Iceberg tables in the lake, like the system tables of Databricks. Any engine that reads the catalog reads them, with the same grants as any other table: there is no special API for their rows.

## The system catalog

Every metastore has exactly one system catalog, named `system`. It is:

- **Owned by the reserved principal `system`.** No token identifies a person or service principal by that name; only the platform's own export jobs act as it. Creating another catalog named `system` is refused.
- **Open to every workspace.** It is not bound to workspaces, so a grant is all a reader needs.
- **Written only by export jobs.** A `system_export` job, run by a data-plane agent like any other job, is the only thing that creates, writes or drops anything in it.

## What the tables hold

### `system.access.audit`

One row per API call to the metastore: the same events as the [audit log](/guides/security/audit/). The key is `event_id`.

- **When and where**: `event_time`, the `account_id`, and the calling `workspace_id` (empty when the call failed authentication).
- **Who**: the `principal` (empty when the call failed authentication), whether the call was `internal` - a platform job worker acting for the principal - and the `job_id` it acted for, the connection's `source_address` and the `user_agent`.
- **What**: the `service` (the operation's API tag, such as `catalog` or `jobs`), the `action` (the operation id, such as `updatePermissions`), the HTTP `method` and `path`.
- **Outcome**: the `status_code` and, for an error, the `error_code`.
- **Request parameters**: `request_params`, the JSON body of a governance change. Other calls keep none.

The export jobs' own catalog calls, made as `system`, stay in the live audit log only. Exporting them would make every export queue the next one.

### `system.lakeflow.job_runs`

One row per job, holding its latest state; a job's row is replaced as it moves from `pending` to `running` to a final state. The key is `job_id`.

- **Identity**: `job_id`, `account_id`, `workspace_id` and the job `kind`.
- **State**: `status`, `attempt` and `max_attempts`, and the `error` of a failed job.
- **People**: the `owner` and the `run_as` principal every table access was checked as.
- **Times**: `created_at`, `finished_at` and `updated_at`.

The `system_export` jobs themselves are left out.

Column names and types are fixed when a table is first created. The account console's **System tables** area lists both tables with their columns and marks each key.

## Freshness

The export is incremental. Each system table has an export cursor; on every export interval the scheduler looks for source rows past the cursor and queues one `system_export` job for the table, never more than one open at a time. The job merges its batch into the table on the table's key in one Iceberg commit, and only then does the cursor move.

| Setting | Default | Meaning |
| --- | --- | --- |
| `LAKE_SYSTEM_EXPORT_INTERVAL_SECS` | `300` | How often the scheduler looks for rows to export. `0` turns the export off. |
| Export lag | 30 seconds | Rows newer than this wait for the next run, so a batch never cuts through calls still being recorded. |
| Batch size | 1,000 rows | The most rows one export job carries; a backlog drains over several runs. |

So a row reaches its table within two export intervals of being recorded - about ten minutes with the defaults - as long as a data-plane agent is connected. With no agent, export jobs wait as `pending` and nothing is lost: the rows are exported once an agent claims them.

Because each run merges on the key, a retried or replayed export leaves the same table. The **System tables** area shows each table's pending rows, when it was last exported and the state of its last export job.

## Grant access

Nobody can read a system table by default, account and metastore admins included. A metastore admin grants access like on any other table, and the grant is itself an audited event:

```sh
LAKE=http://127.0.0.1:8480/api/2.1/unity-catalog

curl -s -X PATCH "$LAKE/permissions/catalog/system" \
  -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
  -d '{"changes": [{"principal": "auditors", "add": ["USE CATALOG"]}]}'

curl -s -X PATCH "$LAKE/permissions/schema/system.access" \
  -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
  -d '{"changes": [{"principal": "auditors", "add": ["USE SCHEMA"]}]}'

curl -s -X PATCH "$LAKE/permissions/table/system.access.audit" \
  -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
  -d '{"changes": [{"principal": "auditors", "add": ["SELECT"]}]}'
```

Only `BROWSE`, `USE CATALOG`, `USE SCHEMA`, `SELECT` and `EXTERNAL USE SCHEMA` can be granted on the system catalog or anything in it. Any other privilege, `ALL PRIVILEGES` included, is refused. In the console, the grant dialog of the system catalog, its schemas and its tables offers only these.

## Query a system table

### With a SQL job

A SQL job attaches its catalog as `lake`. Submit one on the `system` catalog as a principal holding `SELECT`:

```sh
curl -s -X POST http://127.0.0.1:8480/api/1.0/lake/jobs \
  -H 'Authorization: Bearer dev:alice' -H 'Content-Type: application/json' \
  -d '{"kind": "sql", "payload": {"catalog": "system",
       "sql": "SELECT action, count(*) AS calls FROM lake.access.audit WHERE status_code >= 400 GROUP BY action ORDER BY calls DESC"}}'
```

Or use **Submit SQL job** in the workspace console's **Jobs** area and pick the `system` catalog. The job runs as you, so it reads what your grants allow. See [Jobs and schedules](/guides/data-engineering/jobs-and-schedules/).

### With DuckDB

Attach the system catalog the way [Connect DuckDB](/develop/connect-duckdb/) attaches any other, with `'system'` as the warehouse:

```sql
INSTALL iceberg;
LOAD iceberg;

CREATE SECRET lake_token (TYPE ICEBERG, TOKEN 'dev:alice');

ATTACH 'system' AS sys (
  TYPE ICEBERG,
  SECRET lake_token,
  ENDPOINT 'http://127.0.0.1:8480/api/2.1/unity-catalog/iceberg',
  ACCESS_DELEGATION_MODE 'vended_credentials'
);

SELECT event_time, principal, action, status_code
FROM sys.access.audit
ORDER BY event_time DESC
LIMIT 20;

SELECT kind, status, count(*) FROM sys.lakeflow.job_runs GROUP BY ALL;
```

Your own DuckDB is an external engine, so it also needs `EXTERNAL USE SCHEMA` on the schema, which only the catalog owner may grant. The platform worker, `lake-worker`, is an internal caller and needs only `SELECT` with usage:

```sh
LAKE_TOKEN=devjob:alice target/release/lake-worker \
  --endpoint http://127.0.0.1:8480/api/2.1/unity-catalog/iceberg \
  --catalog system \
  --sql "SELECT principal, count(*) FROM lake.access.audit GROUP BY principal"
```

## Read-only rules

Every caller is refused with `PERMISSION_DENIED` ("the system catalog is read-only") when it tries to:

- create, write or drop anything in the system catalog,
- set a row filter or column mask on a system table,
- transfer ownership of the catalog or anything in it,
- grant a privilege outside the grantable list.

That holds for account admins, metastore admins and every other principal alike.

## Retention

The system tables keep their rows; nothing deletes them yet. The live audit log behind them is trimmed: an event older than the retention period (`LAKE_AUDIT_RETENTION_DAYS`, 90 days by default) is deleted from the metastore only after it has reached `system.access.audit`. Use the system table for anything older than the retention period.

## Limits in this release

- Two tables only. There is no `information_schema`, lineage, billing or query-history system table yet.
- Gateway queries and the agent stream's job transitions are not metastore API calls, so they are not in `system.access.audit`; job transitions reach `system.lakeflow.job_runs` instead.
- System tables take no row filter or column mask, so a reader with `SELECT` on `system.access.audit` sees every workspace's events. A workspace admin who should see only their workspace's events reads them through the [workspace audit log](/guides/security/audit/#who-can-read-the-audit-log) instead.
- Columns are fixed once a table exists; adding one later needs a schema-evolution step that does not exist yet.
- Each export is one small Iceberg commit. Compaction and snapshot expiry wait for table maintenance, so keep the export interval in minutes.

## Next steps

- [Audit](/guides/security/audit/) - what the audit log records and who can read it.
- [Privileges and ownership](/guides/governance/privileges-and-ownership/) - how grants and usage combine.
- [Phase 4 release notes](/release-notes/phase-4/) - what shipped and the scope cuts.
