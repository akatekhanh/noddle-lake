---
title: Accounts and workspaces
description: The account, its metastore and workspaces, the admin roles, and how they are configured in development.
---

An **account** is the top of the hierarchy: it holds one metastore (a phase-1 scope cut), the workspaces attached to it, and the account-level users, service principals and groups. Workspaces separate teams and environments; catalogs, schemas and tables live in the metastore and are shared across workspaces unless a catalog is [isolated](/guides/governance/workspaces-and-bindings/).

## Admin roles

| Role | Scope | Does |
| --- | --- | --- |
| `ACCOUNT_ADMIN` | account | Creates workspaces, manages groups and workspace assignments. No data access. |
| Metastore admin | metastore | Manages grants and ownership of any securable; creates catalogs. No data access by default. |
| `WORKSPACE_ADMIN` | workspace | Manages the workspace's members and every job in it. No data access. |

None of these roles reads data by itself; data access always comes from grants. The specification is in the [Privileges reference](/reference/generated/privileges/#administrative-scopes).

## In development

The account, its metastore and the `default` workspace are created when the metastore starts. Admins come from the environment:

| Variable | Meaning | Default |
| --- | --- | --- |
| `LAKE_METASTORE_ADMINS` | Comma-separated metastore admins | none (`dev/bootstrap.sh` writes `admin`) |
| `LAKE_ACCOUNT_ADMINS` | Comma-separated account admins | the metastore admins |

There is one development account per metastore process. Multiple accounts, and multiple metastores per account, are part of the extension layer (ADR-003) and not built.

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

A workspace name is unique in the account and is also the `@<workspace>` suffix of development tokens. A workspace's creator becomes its `WORKSPACE_ADMIN`; add or remove `MEMBER` and `WORKSPACE_ADMIN` with `updateWorkspaceMembers`. A member who is not `WORKSPACE_ADMIN` cannot change membership.

`listWorkspaces` returns only workspaces the caller is a member of. Workspaces cannot be renamed or deleted through the API yet.

## Tenancy

Each request resolves the tenant once, from the authenticated token, never from forwarded headers. The metastore's tenant tables carry the account and workspace ids under forced Postgres row-level security, keyed on per-transaction settings, so isolation holds in the database and not only in handlers (P-TENANT-01). Object ids are UUIDs, so authorization tuples cannot collide across tenants.

## In the console

Sign in as an account admin (on the local stack, `admin`) to land in the account console. Its **Workspaces** area lists every workspace with member counts, creates workspaces, and manages members in a slide-over. Inside a workspace, **Settings** lists its members for everyone and lets workspace admins change them. See [Workspaces in the tour](/get-started/tour-of-the-web-console/#workspaces).

## Next steps

- [Workspaces and bindings](/guides/governance/workspaces-and-bindings/) - isolate catalogs to workspaces.
- [Users, groups and service principals](/guides/admin/users-groups-and-service-principals/) - the identities you add to workspaces.
- [REST API: workspaces](/reference/generated/rest-api/#workspaces) - every workspace operation.
