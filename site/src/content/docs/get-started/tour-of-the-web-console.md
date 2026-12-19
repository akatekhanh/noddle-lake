---
title: Tour of the web console
description: The account console and the workspace console, how to sign in on the local stack, what each area does, how permissions show, and how to open the console from another machine.
---

The web console is a Next.js app (ADR-012) that runs on port 3470 of the local stack. It is two consoles in one app, with separate navigation and URL roots, like the account console and the workspace UI of Databricks:

| Console | URL root | Who | Areas |
| --- | --- | --- | --- |
| Account console | `/account` | `ACCOUNT_ADMIN` | Workspaces, Identity, Catalog, Data planes, Audit log, System tables |
| Workspace console | `/w/<workspace>` | Members of that workspace | Lakehouse: Catalog, SQL, Jobs, Databases, Compute, Workflows, Query insights, Settings. AI: Catalog, Models, Model serving, AI gateway, Vector search, Feature tables, Playground, Compute, Settings |

They are separate because they answer to different scopes. The account console is control-plane administration across workspaces, and nothing in it reads table data. The workspace console is data work in one workspace: the workspace in the URL is the calling workspace of every request it makes, so catalog bindings, job visibility and marts all follow it. The two shells share only the UI kit and the API layer, so either can become its own deployment later.

Every check happens on the server. The console hides actions you cannot take, but hiding is a convenience: a call it lets through is still checked by the metastore.

## Sign in on the local stack

Start the stack with `dev/up.sh` (see the [Quickstart](/get-started/quickstart-local-stack/)), then open `http://localhost:3470`.

![The development sign-in form with a principal name field](../../../assets/console/sign-in.png)

The local stack has development sign-in only, while ADR-016 (the identity provider) is open. Name the **account** and a **principal** in it; leave the account empty for the development account the local stack seeds. The console keeps both in a session cookie and calls the metastore as `Bearer dev:<name>@<account>/` from the account console and `Bearer dev:<name>@<account>/<workspace>` from the workspace console; without an account it sends `dev:<name>` and `dev:<name>@<workspace>`, which name the development account. The metastore accepts these tokens only on a loopback address, so this sign-in never exists in a deployed console.

Where you land depends on who you are:

- `admin` is the metastore admin that `dev/bootstrap.sh` writes into `LAKE_METASTORE_ADMINS`, and account admins default to the metastore admins (`LAKE_ACCOUNT_ADMINS`). Signing in as `admin` opens the account console.
- Any other name opens the first workspace you are a member of. Every principal is a member of the `default` workspace.

A switcher at the bottom of the sidebar moves between your workspaces and, for account admins, to the account console.

## Account console

### Workspaces

![Workspaces in the account console with the analytics workspace's members in a slide-over](../../../assets/console/account-workspaces.png)

An overview card at the top shows the account: its deployment mode, its status, and usage against each quota - workspaces, and workspaces created in the last 24 hours. Below it, every workspace of the account, with its member and admin counts. **Create workspace** shows the same quota usage; past a quota the metastore refuses with `RESOURCE_EXHAUSTED`, and the dialog says which quota is full and that only the platform team raises it. In a hybrid account it also asks for the data plane the workspace runs on. It attaches a new workspace to the account's metastore and makes you its workspace admin. Click a row to open its members in a slide-over: add a user or group as `MEMBER` or `WORKSPACE_ADMIN`, change a level, or remove a member. **Open workspace** takes you to its workspace console.

### Identity

![The analysts group and its members in the Identity area](../../../assets/console/account-identity.png)

Account groups (SCIM). Create a group, add or remove members, or delete it. Grants, workspace memberships and database instance permissions given to a group apply to its members; membership is read from here at check time, never from token claims.

### Catalog

The account's metastores, one per region, with region, metastore admin, catalog count and assigned workspaces. Open one for its id, region and storage root; change the metastore admin to a user or a group; turn external data access on or off, after a confirmation (external engines still need `EXTERNAL USE SCHEMA` on each schema); and follow an assigned workspace to its members. An **External data** section is empty until storage credentials, external locations and connections arrive. The catalogs themselves are browsed from a workspace.

### Data planes

![Data planes: deployment mode, connected agents, free slots and running jobs, and the agents table](../../../assets/console/account-data-planes.png)

The deployment mode (SaaS or hybrid) and every data-plane agent connected over the agent stream: its id (the CN of its client certificate), version, capabilities, connection time, last heartbeat, free slots and running jobs. The page refreshes every 10 seconds while the tab is visible. It shows health only, never table data or job SQL.

**Registered data planes** lists the account's data planes - managed (the platform's, read-only) or customer (registered by the account in hybrid) - with every agent identity, whether it is connected, its last heartbeat and whether it is revoked. In a hybrid account, **Register data plane** adds one with its first agent identity, **Add agent** registers another, and **Revoke** - after a confirmation - closes the agent's stream and refuses that identity for good.

### Audit log

The account's audit log: one event per API call, newest first, with its time, principal (marked `internal` or `job` when a job worker made the call), action and service, workspace, outcome and source address. Filter by time window (a preset or a custom range), principal, action, outcome and workspace; principal and action apply when you press Enter, and **Older** and **Newest** page through the log. Click an event to open every field in a slide-over, with the request parameters of a governance change as formatted JSON. See [Audit](/guides/security/audit/).

### System tables

The tables of the read-only `system` catalog - `system.access.audit` and `system.lakeflow.job_runs` - with their columns and key, the rows waiting for the next export, when each was last exported and the state of its last export job. The page refreshes every 30 seconds while the tab is visible. A card shows how to grant `USE CATALOG`, `USE SCHEMA` and `SELECT` and query a table with a SQL job or DuckDB, and a link opens the `system` catalog in one of your workspaces' catalog explorer. It never shows rows: reading them is an ordinary table read. See [System tables](/guides/admin/system-tables/).

## Workspace console

### Products

When a workspace has more than one product, a switcher at the top of the sidebar picks between **Lakehouse** and **AI**; the navigation follows it, and the choice is remembered per user and workspace. The catalog, compute and settings are in both. Opening a link to an area of the other product switches to it. AI areas, compute, workflows and query insights have pages that say what they will hold; they fill in as those areas ship.

### Catalog

![The catalog explorer showing the columns of demo.sales.orders](../../../assets/console/catalog-table.png)

At the catalog root a strip names the metastore behind the workspace's catalogs; account admins also see its region and admin and a link to it in the account console. A tree of catalogs, schemas and tables on the left, filterable and keyboard navigable, with the selected object on the right. You see the catalogs you may browse.

- **Catalog**: schemas, details, permissions, and a **Workspaces** tab for isolation and bindings (bind a workspace read-write or read-only, or remove it).
- **Schema**: tables, details and permissions.
- **Table**: columns, details, permissions and policies. Reading the table needs `SELECT`; the permissions and policies tabs need `MANAGE` instead, so an owner can manage a table they cannot read. Under **Policies** a `MANAGE` holder sets or removes the row filter and column masks.

Create a catalog or a schema from the explorer. Tables are created by jobs or by engines through the Iceberg REST catalog.

The `system` catalog carries a **System** badge and a read-only note on the catalog, its schemas and its tables. Nobody can create, write or set policies there, so those controls are hidden, and its grant dialog offers only the privileges that may be granted on it: `BROWSE`, `USE CATALOG`, `USE SCHEMA`, `SELECT` and `EXTERNAL USE SCHEMA`.

### SQL

![The SQL area with the marts pane and the rows of orders_mart](../../../assets/console/sql.png)

A SQL editor over served marts. Queries go from the browser straight to the query gateway with a short-lived data token, and the results show in a data table with the elapsed time, a truncation notice and a copy button. The marts pane lists the marts whose source table you may `SELECT`; from it you query a mart, refresh it to the source table's current snapshot, or create a new one.

### Jobs

![The Jobs area with a SQL job's run detail open in a slide-over](../../../assets/console/jobs.png)

The runs of this workspace you can view, newest first: SQL jobs, mart copies, syncs and instance provisioning. Workspace admins see every run. Filter by state or text, page through older runs, and submit a SQL job (pick a catalog; it is attached as `lake`). A run opens in a slide-over with its state timeline, attempts and result summary, a **Cancel** button while it is active, and its permissions for `CAN_MANAGE` holders. Active runs refresh every 2 seconds.

### Databases

![The app_db database instance in an expanded slide-over with its synced table](../../../assets/console/databases.png)

Operational Postgres instances of this workspace that you hold `CAN_USE` on. Create an instance (provisioning runs as a job), then open it to manage:

- **Synced tables**: lake tables copied into Postgres at a pinned snapshot; refresh a `TRIGGERED` one to the current snapshot.
- **Change feeds**: Postgres changes applied back to a lake table, with the last applied LSN.
- **Permissions**: the instance's `CAN_USE`, `CAN_MANAGE` and `IS_OWNER` levels.

The owner can delete the instance.

### Settings

![Settings: the analytics workspace's members and their levels](../../../assets/console/settings.png)

This workspace's explicit members and their levels. Workspace admins, and account admins, add and remove members and change levels; members see the list read-only. The `default` workspace is open to everyone without being listed.

Workspace admins also get an **Audit log** tab: the events of calls made from this workspace, with the same filters, paging and event slide-over as the account console's audit log, minus the workspace filter. Members who are not admins do not see the tab.

## How permissions show

Each catalog, schema and table has a **Permissions** tab with its direct grants, one row per principal.

![The Permissions tab of the demo catalog with Grant and Explain access buttons](../../../assets/console/catalog-permissions.png)

- **Grant** and the revoke controls show only when you effectively hold `MANAGE` on the object. Without it you see only your own grants.
- **Explain access** opens a slide-over with the effective privileges of a principal on the object, each with its sources: a direct grant, a grant to a group, a grant inherited from a parent, ownership, or metastore admin. A `MANAGE` holder can explain anyone's access; others see their own. The check is made from the current workspace, so catalog bindings apply.

![Explain access for analyst-1 on demo.sales.orders: privileges inherited from the demo catalog through the analysts group](../../../assets/console/explain-access.png)

Jobs and database instances are workspace objects with their own levels instead: `CAN_VIEW`, `CAN_MANAGE_RUN`, `CAN_MANAGE` and `IS_OWNER` for a job; `CAN_USE`, `CAN_MANAGE` and `IS_OWNER` for an instance. Their permissions tab needs `CAN_MANAGE`.

## Open the console from another machine

The console (3470), Keycloak (8470, where sign-in happens) and the query gateway (8485) listen on `127.0.0.1` only, and the browser calls all three. Forward them through SSH from the machine with the browser:

```sh
ssh -L 3470:127.0.0.1:3470 -L 8470:127.0.0.1:8470 -L 8485:127.0.0.1:8485 <user>@<dev-host>
```

Then open `http://localhost:3470` on that machine. The console calls the gateway at `http://localhost:8485`, which the tunnel carries, and the gateway allows that origin (`LAKE_GATEWAY_ALLOWED_ORIGINS`). Keep the local port numbers the same as the remote ones; a different console port would be a different origin.

## Next steps

- [Web console release notes](/release-notes/web-console/) - what shipped and the known gaps.
- [Privileges and ownership](/guides/governance/privileges-and-ownership/) - what the permissions tabs grant.
- [Jobs and schedules](/guides/data-engineering/jobs-and-schedules/) - the job lifecycle behind the Jobs area.
