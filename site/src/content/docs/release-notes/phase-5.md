---
title: Phase 5
description: In progress - SaaS tenancy as Databricks has it - one account per customer, many workspaces per account, quotas, registered data planes, products and the platform's own console.
---

:::caution[In progress]
Phase 5 is being built. This page lists what has landed so far and what is still planned; it changes until the phase ships. The exit criteria are in `architecture.yaml#rollout.phase_5`.
:::

Phase 5 turns the single development account into SaaS tenancy (ADR-024): each customer is one account that its own admins run, with many workspaces attached to the account's metastore, and nothing - token, list, job or store - ever spans two accounts.

## Landed

### Web console

- **Sign-in names the account.** The development sign-in takes an account and a principal; the console sends `dev:<name>@<account>/` from the account console and `dev:<name>@<account>/<workspace>` from the workspace console. Leaving the account empty keeps today's tokens, which name the development account.
- **Account overview and quotas.** The account console's **Workspaces** page shows the account's mode, status and usage against `max_workspaces` and `workspace_creations_per_day`. **Create workspace** shows the same usage and explains a `RESOURCE_EXHAUSTED` refusal inline.
- **Hybrid data planes.** In a hybrid account, **Create workspace** requires the data plane the workspace runs on, and **Data planes** registers customer data planes and adds or revokes agent identities, each revocation confirmed first.
- **Account console > Catalog.** The account's metastores with their region, storage root, metastore admin and assigned workspaces; change the metastore admin and turn external data access on or off. The catalog explorer names the metastore at its root.
- **Metastore permissions.** A metastore's **Permissions** tab lists its grants (`CREATE CATALOG`, `CREATE STORAGE CREDENTIAL`, `CREATE EXTERNAL LOCATION`, `CREATE CONNECTION`); only the metastore admin grants them, also from **Metastore permissions** at the catalog root. **Create catalog** is disabled for callers without `CREATE CATALOG` and says whom to ask.
- **Platform console.** Staff sign in to `/platform` with their own session; accounts are records with status, mode, quotas, products and add-on engines (Spark, Trino; DuckDB is always on, ADR-027). A name that is not a platform admin gets one page that says so.
- **Products.** New accounts get both products unless the platform admin picks fewer; a server that does not list them is treated as having both. A workspace with more than one product gets a Lakehouse / AI switcher; the navigation follows the selected product, remembered per user and workspace. AI areas have pages that say what they will hold until they ship.
- **Monochrome theme.** The console and these docs use a neutral grey palette with ink as the only emphasis.

The console was built against the API contract before the server side; until the metastore serves the new operations, the overview card, data-plane registrations and the account Catalog area show the server's refusal instead of data.

## Planned in this phase

- Accounts provisioned by the platform: the account, its metastore, OpenFGA store, storage root, default workspace, system catalog and first admin in one idempotent step.
- No built-in account anywhere in the metastore, the agent stream or the query gateway; account admins from the account's own roles.
- Suspending an account refuses every call of its principals and stops offering its jobs; reactivating restores it as it was (AC-TEN-03).
- Quotas enforced on `createWorkspace` (AC-TEN-04).
- Agents registered per data plane; jobs offered, claimed and relayed only within a workspace's data plane; revoked agents refused on connect and on their next heartbeat (AC-TEN-05, fixes R-11).
- A BYOC deployment as its own metastore serving one account, pulling its record and quotas and pushing only health and usage (AC-TEN-06).

## Scope cuts

- One region; multi-region metastores come later.
- Support access to an account, granted by its admin, comes later.
- Closing and deleting accounts, billing and plans come later.
- Creating the cloud resources of a BYOC deployment waits for packaging (ADR-017); the deployment itself runs as local processes.
- Agents enroll by registering the CN of a certificate the dev CA signed.

## Defaults in use

- ADR-016 open: development tokens name the account; per-account OIDC comes with ADR-016.

## Next steps

- [Accounts and workspaces](/guides/admin/accounts-and-workspaces/) - the tenancy model and the three modes.
- [Deployment modes](/guides/admin/deployment-modes/#where-each-console-runs) - where each console runs.
- [Phase 4](/release-notes/phase-4/) - the audit log and system tables.
