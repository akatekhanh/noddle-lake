---
title: Phase 4
description: The platform accounts for itself - an append-only audit log of every API call, and a read-only system catalog with the audit log and job runs as Iceberg tables.
---

Phase 4 makes the platform account for itself: every API call lands in an append-only audit log, and the platform's own records are published as read-only Iceberg tables in a system catalog that any engine reads with ordinary grants. The exit criteria are in `architecture.yaml#rollout.phase_4`.

## Shipped

### Audit log

- **One event per API call** (P-AUDIT-01): one audit layer wraps every metastore route, so allowed, denied, unauthenticated and invalid calls all produce exactly one event naming the caller, the action and the outcome (AC-AUDIT-01).
- **Request parameters for governance changes**: operations marked `x-audit-request-body` in the API contract keep their JSON body, cut off past 16 KiB; no other body is kept, and never a token. A contract test keeps the server's list equal to the marked operations.
- **Append-only**: no API operation can change or delete an event; the request-path database role holds only `SELECT` and `INSERT`, a trigger refuses every update, and only the scheduler deletes events past retention that already reached the system table (AC-AUDIT-02).
- **Tenant isolation**: events carry the account and the calling workspace under the same row-level security as other tenant tables, indexed for newest-first listing by account, workspace, principal and action.
- **Two listings**: `listAuditEvents` for `ACCOUNT_ADMIN`s and `listWorkspaceAuditEvents` for a workspace's admins, with filters on principal, action, outcome, time and (account only) workspace, and keyset paging (AC-AUDIT-03).

See [Audit](/guides/security/audit/).

### System tables

- **The system catalog**: one per metastore, named `system`, owned by the reserved principal `system` and open to every workspace. The name is reserved, and a token naming the principal `system` is refused (AC-SYS-03).
- **`system.access.audit`** (key `event_id`) and **`system.lakeflow.job_runs`** (key `job_id`, one row per job with its latest state).
- **Exported by the data plane**: the scheduler queues a `system_export` job per table when rows wait past the export cursor; an agent runs it through a DuckDB worker as one Iceberg `MERGE` on the table's key, so a replayed run leaves the same table (AC-SYS-01). The job kind and the agent capability `system_export` are in `contracts/agent.proto`.
- **Read-only for everyone**: every create, write, drop, policy, ownership transfer and grant outside `BROWSE`, `USE CATALOG`, `USE SCHEMA`, `SELECT` and `EXTERNAL USE SCHEMA` is refused, admins included; `SELECT` granted on a system table lets the grantee read it with DuckDB (AC-SYS-02).
- **`listSystemTables`**: the tables with their columns, keys, pending rows and last export, for the account console.

See [System tables](/guides/admin/system-tables/).

### Web console

- **Account console > Audit log**: filter by time window, principal, action, outcome and workspace; page through older events; open an event's details and request parameters in a slide-over.
- **Account console > System tables**: each table's columns with its key marked, pending rows, last export and last export job, and how to grant and query them.
- **Workspace console > Settings > Audit log**: the workspace's events for its admins; members do not see the tab.
- **Catalog explorer**: the system catalog carries a **System** badge and a read-only note; create schema, isolation, bindings and policy editing are hidden there, and the grant dialog offers only the grantable privileges.

See the [Tour of the web console](/get-started/tour-of-the-web-console/).

## Scope cuts

- The audit event is written after the call is handled, outside the transaction of the change it records (R-13): if the metastore stops in between, or the write fails, the change stands without its event.
- Query gateway queries and job transitions reported over the agent stream are not metastore API calls and get no audit event; job transitions reach `system.lakeflow.job_runs` instead. Query history waits for a data-plane system table.
- Calls that fail authentication are recorded against the one account the metastore serves (ADR-016 open).
- No `information_schema`, lineage, billing or query-history system tables yet; `information_schema` needs per-caller filtering.
- No row filters or column masks on system tables, so a workspace admin reads the workspace's events through the workspace audit log, not SQL.
- A system table's columns are created once; adding a column later needs a schema-evolution step that does not exist yet.
- Each export is one Iceberg commit with one small data file; compaction and snapshot expiry wait for table maintenance, so the export interval stays in minutes.
- Rows recorded within the export lag (30 seconds) wait for the next run, so a row reaches its table within two export intervals.

## Defaults in use

- `LAKE_SYSTEM_EXPORT_INTERVAL_SECS` 300 (`0` turns the export off), an export lag of 30 seconds, and at most 1,000 rows per export job.
- `LAKE_AUDIT_RETENTION_DAYS` 90.
- ADR-016, ADR-017, ADR-019 and ADR-020 as in phase 3.

## Next steps

- [Audit](/guides/security/audit/) - what is recorded, who can read it, and the R-13 caveat.
- [System tables](/guides/admin/system-tables/) - grant and query the system catalog.
- [Phase 3](/release-notes/phase-3/) - row filters and masks, operational Postgres and hybrid mode.
