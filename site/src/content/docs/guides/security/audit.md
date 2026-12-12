---
title: Audit
description: The audit log - one append-only event per API call - what it records and never records, who can read it, how long it is kept, and where it falls short.
---

Every call to the metastore's API produces exactly one audit event, whatever its outcome: allowed, denied, failed authentication or failed validation. Events are append-only. They can be read live in the console and through the API, and they also reach the system table `system.access.audit`, where any engine reads them with ordinary grants (see [System tables](/guides/admin/system-tables/)).

## What an event records

| | Fields |
| --- | --- |
| **Who** | The principal; whether the call was internal - a platform job worker acting for the principal - or external; the job a job token belongs to. |
| **Where** | The account, the calling workspace, the connection's source address and the user agent (cut off past 256 characters). |
| **What** | The service (the operation's API tag, such as `catalog`, `permissions` or `jobs`), the action (the operation id, such as `updatePermissions`), the HTTP method and the path without its query string. |
| **Outcome** | The status code and, for an error, the error code. |
| **Request parameters** | For governance changes only: the JSON body as sent. |

A call to a path that no operation serves is recorded with the service and action `unknown`. A call that fails authentication is recorded with no principal and no workspace. The source address is the peer address of the connection; forwarded headers are not trusted, so behind a proxy it is the proxy's address.

### Never recorded

An event never holds table data, query text, job SQL, tokens, storage credentials or Postgres secrets. Request bodies are kept only for the operations below, and none of them carries SQL, Iceberg metadata or a credential.

## Request parameters of governance changes

The operations that change who may do what keep their request body as the event's request parameters:

- **Catalog structure and isolation**: create a catalog, update a catalog (comment, owner, isolation mode), change workspace bindings, create a schema.
- **Grants and levels**: update permissions on a securable, update job permissions, update database instance permissions.
- **Workspaces and identity**: create a workspace, change workspace members, create a group, patch a group's members or name.
- **Policies**: set a row filter, set a column mask.
- **Access and serving**: request temporary table credentials (which table and which access, never the credentials returned), request a data token, create a mart.
- **Operational Postgres**: create a database instance, a synced table or a change feed.

The body is kept as sent, whether the call succeeded or not, so a refused grant shows what was asked for. A body larger than 16 KiB, or one that is not JSON, is replaced by `{"truncated": true}`. Every other operation keeps no body at all. The marked operations are listed in the API contract (`x-audit-request-body`), and a test keeps the server's list equal to it.

## Who can read the audit log

| Reader | Sees | Where |
| --- | --- | --- |
| `ACCOUNT_ADMIN` | Every event of the account | Account console > **Audit log**, or `GET /api/1.0/lake/audit-events` |
| `WORKSPACE_ADMIN` | Events whose calling workspace is their workspace | Workspace console > **Settings** > **Audit log**, or `GET /api/1.0/lake/workspaces/{id}/audit-events` |
| Anyone granted `SELECT` on `system.access.audit` | Every exported event of the account | Any engine; see [System tables](/guides/admin/system-tables/#query-a-system-table) |

A workspace member who is not its admin is refused. Both listings take the same filters - `principal` and `action` (exact matches), `outcome` (`success` for a status below 400, `failure` from 400), `start_time` (inclusive) and `end_time` (exclusive) in epoch milliseconds - and the account listing also takes `workspace_id`. Events come newest first and page with `page_token`:

```sh
curl -s "http://127.0.0.1:8480/api/1.0/lake/audit-events?principal=bob&outcome=failure&max_results=20" \
  -H 'Authorization: Bearer dev:admin' \
  | jq '.events[] | {event_time, action, status_code, error_code, request_params}'
```

Pass the `next_page_token` of a response as `page_token` for the next, older page; the last page has none. Nobody can change or delete an event through the API. The database role that serves requests can only insert and read events, and an update is refused for every role; only retention deletes.

## Retention

Events stay in the live log for 90 days by default (`LAKE_AUDIT_RETENTION_DAYS`). An older event is deleted only after it has reached `system.access.audit`, so nothing is lost while the export is behind or turned off; the system table keeps it after that. A row reaches the system table within two export intervals while a data-plane agent is connected.

## Known gap: an event can be missing

The event is written just after the call is handled, not in the same database transaction as the change it records (risk R-13 in the architecture contract). If the metastore stops between the two, or writing the event fails, the change stands without its event. A failed write is logged and counted, and the caller still gets its response. Until the event of a change is written in the same transaction as the change, a missing event can be found only by comparing the system tables with the metastore's own records, such as current grants.

Two more things are not in the audit log:

- Queries through the query gateway and job transitions reported over the agent stream are not metastore API calls. Job transitions are in `system.lakeflow.job_runs`; query history waits for a data-plane system table.
- On the local stack, calls that fail authentication are recorded against the one account the metastore serves, because there is no identity provider yet (ADR-016).

## In the console

**Account console > Audit log.** The account's events in a table: time, principal (marked `internal` or `job` when a job worker made the call), action with its service and path, workspace, outcome and source address. Filter by time window (last hour, 24 hours, 7 or 30 days, everything retained, or a custom range), principal, action, outcome and workspace; principal and action apply when you press Enter. **Refresh** re-reads the newest events, and **Older** and **Newest** page through the rest. Click an event to open every field in a slide-over, with the request parameters as formatted JSON. Filters, the page and the open event live in the URL, so a view can be bookmarked and shared.

**Workspace console > Settings > Audit log.** The same table and filters, without the workspace filter, for the workspace's admins. Members who are not admins do not see the tab.

## Next steps

- [System tables](/guides/admin/system-tables/) - query the audit log with SQL or DuckDB.
- [Privileges and ownership](/guides/governance/privileges-and-ownership/) - the grants whose changes the audit log records.
- [Phase 4 release notes](/release-notes/phase-4/) - what shipped and the scope cuts.
