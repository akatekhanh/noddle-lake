---
title: Web console
description: The account console and the workspace console - what shipped in each area, and the known gaps.
---

The web console ships as two consoles in one Next.js app (ADR-012) on port 3470 of the local stack: an account console for `ACCOUNT_ADMIN`s and a workspace console for the members of each workspace. Both are built from one compact UI kit on Tailwind CSS and Radix primitives (ADR-023), in the palette of `architecture.yaml#ui` (neutral, with the Noddle violet accent). See the [Tour of the web console](/get-started/tour-of-the-web-console/) for a walkthrough with screenshots.

## Shipped

### Shell and sign-in

- **Two consoles**: `/account` for account administration and `/w/<workspace>` for data work, each with its own sidebar; a switcher moves between your workspaces and, for account admins, to the account console.
- **Landing**: account admins land in the account console, everyone else in their first workspace; a principal in no workspace is told to ask an account admin.
- **Development sign-in** (ADR-016 default): pick a principal name; the session cookie holds the principal only, and the console calls the metastore as `Bearer dev:<name>` or `dev:<name>@<workspace>`. Never deployable.
- **Same-origin API**: the browser calls `/api/*`, which the app forwards to the metastore; SQL queries go to the query gateway directly with a short-lived data token, allowed by the gateway's CORS list (`LAKE_GATEWAY_ALLOWED_ORIGINS`).
- **URL state**: filters, tabs, open slide-overs and pages live in the URL, so a view can be bookmarked and the back button closes a slide-over.

### Account console

- **Workspaces**: list every workspace with member and admin counts, filter, create a workspace (you become its admin), and manage its members and `WORKSPACE_ADMIN`s in a slide-over.
- **Identity**: create and delete account groups, add and remove their members.
- **Data planes**: deployment mode, connected agents with capabilities, heartbeat, free slots and running jobs, refreshed every 10 seconds while visible.

### Workspace console

- **Catalog**: a filterable, keyboard-navigable tree of catalogs, schemas and tables; create catalogs and schemas; table columns and details; grant and revoke on catalogs, schemas and tables; row filter and column masks on tables; catalog isolation and workspace bindings.
- **SQL**: a SQL editor over marts through the query gateway, results in a data table with elapsed time, truncation notice and copy as TSV; a marts pane to query, refresh and create marts.
- **Jobs**: runs of the workspace, newest first, filtered by state and text and paged by the API; submit a SQL job; run detail in a slide-over with a state timeline, attempts and result summary; cancel; job permissions.
- **Databases**: create and delete database instances; synced tables (create, refresh, delete); change feeds (create, refresh, delete) with the last applied LSN; instance permissions.
- **Settings**: the workspace's members; workspace admins and account admins add, remove and change levels.

### Permissions in the UI

- **Grant only with `MANAGE`**: grant and revoke controls appear only when the caller effectively holds `MANAGE` on the object (or `CAN_MANAGE` on a job or instance). The server checks every call regardless.
- **Explain access**: the effective privileges of a principal on a catalog, schema or table, each with its sources (direct, group, inherited, ownership, metastore admin), checked from the current workspace.
- **Honest empty states**: a list you may not read says so, instead of looking empty.

### Gates

`npm run lint` (no warnings), `npm run typecheck`, `npm run build`, unit tests with Vitest, and a Playwright smoke test per area against the dev stack (`web/e2e/`).

## Known gaps

- **No principal directory.** There is no API that lists users, so every principal picker (grant, explain access, add member, group members) takes free text. A misspelled name is accepted as a new principal.
- **An account admin who is not a member cannot list a workspace's members.** Listing members needs `MEMBER` of that workspace. The account console still lets the admin add members, and shows the list that the change returns.
- **Change-feed backfill progress is inferred.** The API reports only the feed's last job and its last applied LSN, so a feed with no applied LSN is shown as backfilling, without a row count or percentage.
- Development sign-in only, until ADR-016 decides the identity provider.

## Next steps

- [Tour of the web console](/get-started/tour-of-the-web-console/) - each area with a screenshot.
- [Quickstart (local stack)](/get-started/quickstart-local-stack/) - start the stack the console runs against.
- [Phase 3](/release-notes/phase-3/) - the platform features the console exposes.
