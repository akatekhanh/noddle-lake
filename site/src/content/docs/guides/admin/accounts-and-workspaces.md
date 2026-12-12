---
title: Accounts and workspaces
description: The tenancy model - one account per customer, many workspaces per account - the three deployment modes, quotas, the admin roles, and how they work on the local stack.
---

Noddle Lake follows the Databricks account model (ADR-024). Each customer is one **account**, and the customer runs it: its admins create workspaces, manage users, service principals and groups, and register data planes. We run the platform underneath. Nothing - a token, a list, a job or a store - ever spans two accounts.

:::note[Phase 5 is in progress]
Multi-account tenancy is being built in phase 5. Until it ships, the metastore serves one development account, and the console sends the account you name at sign-in to a metastore that ignores it. See the [Phase 5 release notes](/release-notes/phase-5/).
:::

## The hierarchy

| Level | Holds |
| --- | --- |
| Platform | Every account, as a record: name, status, deployment mode, region, quotas, workspace count, health and usage. Run by our staff. |
| Account | One metastore per region (one region for now), its workspaces, users, service principals and groups, data planes, audit log and usage. |
| Workspace | A team's or an environment's place to work, attached to the account's metastore. Catalogs live in the metastore and are shared across the account's workspaces unless a catalog is [isolated](/guides/governance/workspaces-and-bindings/). |

Each level has its own console and host: the platform console, the account console and one workspace console per workspace (see [Console hosts](#console-hosts)).

Users, service principals and groups are account-level; a workspace sees only the principals assigned to it. The same person in two accounts is two principals with separate grants.

## Deployment modes

The account model is the same in every mode; the mode decides only where the account's planes run. It is set when the account is created and does not change.

| Mode | Control plane (metastore included) | Where workspaces run |
| --- | --- | --- |
| SaaS | Our shared, multi-tenant control plane. | Our managed data planes, isolated per account: storage root and STS role, serving users, OLTP databases. |
| Hybrid | Our shared, multi-tenant control plane. | Data planes the account registers in its own cloud account. Each workspace is assigned to one of them when it is created; our data planes run nothing of the account. |
| BYOC | A dedicated deployment in the account's own cloud account, operated by us, serving only that account. | That deployment's own data plane. |

A BYOC deployment pulls its account record, status and quotas from the platform and sends back only health and usage; the platform never opens a connection to it. Which component runs where in each mode is in [Deployment modes](/guides/admin/deployment-modes/), and what may leave the customer's account in [Data boundary](/guides/security/data-boundary/).

## How accounts are provisioned

Accounts are created by our platform staff, not through the customer-facing consoles. Provisioning takes the account's name (unique on the platform and never reused), region, deployment mode, products and first account admin, and creates the account, its metastore, the default workspace, the system catalog, its storage root and that admin's role in one step. From then on the account's own admins manage workspaces and identities. Platform staff see accounts only as records: they hold no role inside any account and cannot read its catalogs, data, identities, jobs or audit log. Suspending an account refuses every call of its principals with `PERMISSION_DENIED` and stops offering its jobs to agents; nothing is deleted, and reactivating restores it as it was.

## Quotas

Each account has two quotas, set by the platform when the account is created and changed only by the platform:

| Quota | Default | Meaning |
| --- | --- | --- |
| `max_workspaces` | 10 | Most workspaces the account may have at once. |
| `workspace_creations_per_day` | 5 | Most workspaces it may create in any rolling 24 hours, deleted ones included. |

A `createWorkspace` call past either quota is refused with `429 RESOURCE_EXHAUSTED` and creates nothing. The account console shows usage against each quota on the **Workspaces** page and in the create dialog; ask your platform contact to raise one.

## Admin roles

| Role | Scope | Does |
| --- | --- | --- |
| `ACCOUNT_ADMIN` | account | Creates workspaces, manages groups, workspace assignments and data planes. No data access. |
| Metastore admin | metastore | Manages grants and ownership of any securable; creates catalogs. No data access by default. |
| `WORKSPACE_ADMIN` | workspace | Manages the workspace's members and every job in it. No data access. |

None of these roles reads data by itself; data access always comes from grants. Account admins come from the account's own role assignments, starting with the first admin named at provisioning; an account admin can give or remove the `account_admin` role of a user, service principal or group with a SCIM `PATCH` on `roles`, and the change applies at once. Removing the last account admin is refused with `FAILED_PRECONDITION`. The specification is in the [Privileges reference](/reference/generated/privileges/#administrative-scopes).

## Data planes in hybrid accounts

A hybrid account registers each data plane it runs, with the identities of its agents (the CN of each agent's client certificate). Only registered agents may connect; an agent serves exactly one data plane; a workspace's jobs, marts and databases run only on the data plane it was assigned at creation. Revoking an agent identity closes its stream at once, refuses it on its next connect or heartbeat, and is permanent. SaaS accounts run on the platform's managed data plane, which they see read-only.

## On the local stack

The metastore seeds one development account at start, with its metastore and the `default` workspace. Its admins come from the environment:

| Variable | Meaning | Default |
| --- | --- | --- |
| `LAKE_METASTORE_ADMINS` | Comma-separated metastore admins | none (`dev/bootstrap.sh` writes `admin`) |
| `LAKE_ACCOUNT_ADMINS` | Comma-separated account admins of the development account | the metastore admins |

Development tokens name the account from phase 5: `dev:<name>@<account>/` at account level and `dev:<name>@<account>/<workspace>` in a workspace. A token without an account part, such as `dev:admin` or `dev:admin@analytics`, means the development account. See [Authentication](/develop/authentication/).

## Manage workspaces

```sh
LAKE=http://127.0.0.1:8480/api

curl -s -X POST "$LAKE/1.0/lake/workspaces" \
  -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
  -d '{"name": "analytics"}' | jq

curl -s "$LAKE/1.0/lake/workspaces" -H 'Authorization: Bearer dev:admin' | jq '[.workspaces[] | {id, name}]'
curl -s "$LAKE/1.0/lake/workspaces/$WS" -H 'Authorization: Bearer dev:admin' | jq
curl -s "$LAKE/1.0/lake/workspaces/$WS/members" -H 'Authorization: Bearer dev:admin' | jq
```

A workspace name is unique in the account and is also the workspace part of development tokens. In a hybrid account, `createWorkspace` also takes the `data_plane_id` of one of the account's data planes. A workspace's creator becomes its `WORKSPACE_ADMIN`; add or remove `MEMBER` and `WORKSPACE_ADMIN` with `updateWorkspaceMembers`. A member who is not `WORKSPACE_ADMIN` cannot change membership.

`listWorkspaces` returns only workspaces the caller is a member of. Workspaces cannot be renamed or deleted through the API yet.

## Console hosts

Each console lives on its own host, as in Databricks' accounts and per-workspace deployment hosts:

| Console | Host |
| --- | --- |
| Platform | `platform.<domain>` |
| Account | `<account name>.admin.<domain>` |
| Workspace | `<deployment_name>.<domain>` |

`<domain>` is `LAKE_WEB_DOMAIN`; on the local stack it is `localhost`, so the hosts are `platform.localhost:3470` and so on.

A workspace's **`deployment_name`** is a DNS label (lowercase letters, digits and hyphens, 3 to 40 characters), unique across the platform, set at creation and never changed. Pass it to `createWorkspace`, or leave it out and the name is derived from the workspace name plus a random six-character suffix. The labels `platform`, `admin`, `www`, `api`, `auth`, `static` and `docs` are reserved; a reserved name is `INVALID_PARAMETER_VALUE` and a taken one `ALREADY_EXISTS`. The workspace API returns it with each workspace.

The platform console lists every SaaS and hybrid account with its console URL, ready to hand to the account's admins. A BYOC account's console is on its own deployment's domain, which the platform does not know.

The host decides the zone and the tenant. A session is a host-only cookie: a platform session never exists on an account or workspace host, and a host never accepts another account's session. A mismatch goes to that host's sign-in, never to a read of another tenant's data. With `LAKE_WEB_DOMAIN` unset, the path roots `/platform`, `/account` and `/w/<workspace>` work on the bare domain (tests, single-host deployments).

## Isolation

Each request resolves the account and workspace once, from the authenticated token, never from forwarded headers. The metastore's tenant tables carry the account and workspace ids under forced Postgres row-level security, keyed on per-transaction settings, so isolation holds in the database and not only in handlers (P-TENANT-01). Each account gets its own authorization store and storage root, and object ids are UUIDs, so authorization tuples cannot collide across tenants.

## In the console

Sign in with the account's name and your principal name; leave the account empty on the local stack to use the development account. Account admins land in the account console. Its **Workspaces** page starts with an overview of the account - mode, status and usage against each quota - and lists every workspace with member counts; **Create workspace** shows the quota usage, explains a quota refusal inline and, in a hybrid account, asks for the data plane. **Data planes** lists the account's data planes and their agents, and in a hybrid account registers data planes and adds or revokes agent identities. See the [Tour of the web console](/get-started/tour-of-the-web-console/#workspaces).

## Next steps

- [Deployment modes](/guides/admin/deployment-modes/) - where each plane and console runs.
- [Workspaces and bindings](/guides/governance/workspaces-and-bindings/) - isolate catalogs to workspaces.
- [Users, groups and service principals](/guides/admin/users-groups-and-service-principals/) - the identities you add to workspaces.
- [REST API: workspaces](/reference/generated/rest-api/#workspaces) - every workspace operation.
