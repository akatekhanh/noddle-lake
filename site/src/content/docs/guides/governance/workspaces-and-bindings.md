---
title: Workspaces and bindings
description: The calling workspace, membership, and isolating a catalog to bound workspaces with read-write or read-only bindings.
---

Every request is made in a workspace. The workspace decides two things: whether the caller may act at all (membership), and which catalogs it can reach (bindings). Both are checked in OpenFGA on every call, together with the caller's privileges.

## The calling workspace

The calling workspace travels in the token, never in a header. With development tokens you choose it with a suffix:

| Token | Calls from |
| --- | --- |
| `dev:alice` | the account's `default` workspace |
| `dev:alice@analytics` | the `analytics` workspace |
| `devjob:alice@analytics` | the same, as a platform job worker (internal) |

An unknown workspace name is `UNAUTHENTICATED`. Every principal of the account is a member of `default`.

## Membership

A principal acts only in workspaces it is a `MEMBER` of. A non-member gets `PERMISSION_DENIED` for every call in that workspace, whatever its grants (AC-WS-01). `WORKSPACE_ADMIN` manages members and every job in the workspace, but has no data access.

```sh
LAKE=http://127.0.0.1:8480/api

# Account admins create workspaces; the creator becomes WORKSPACE_ADMIN.
curl -s -X POST "$LAKE/1.0/lake/workspaces" \
  -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
  -d '{"name": "analytics"}' | jq '{id, name}'

# Members can be users or groups (by display name).
curl -s -X PATCH "$LAKE/1.0/lake/workspaces/$WS/members" \
  -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
  -d '{"changes": [{"principal": "analysts", "add": ["MEMBER"]}]}' | jq

curl -s "$LAKE/1.0/lake/workspaces" -H 'Authorization: Bearer dev:bob' | jq '[.workspaces[].name]'
```

`listWorkspaceMembers` returns explicit member rows; the implicit membership of `default` is not listed.

## Catalog isolation

A catalog's `isolation_mode` is `OPEN` or `ISOLATED`:

- **Open** - reachable from every workspace attached to the metastore.
- **Isolated** - reachable only from bound workspaces, even for principals with explicit grants (AC-PERM-06).

A binding is `BINDING_TYPE_READ_WRITE` or `BINDING_TYPE_READ_ONLY`. A read-only binding allows reads and blocks every write from that workspace: `MODIFY`, `CREATE SCHEMA`, `CREATE TABLE`, `MANAGE` below the catalog, and read-write temporary credentials.

```sh
# Isolate. With no bindings yet, the calling workspace is bound read-write first.
curl -s -X PATCH "$LAKE/2.1/unity-catalog/catalogs/demo" \
  -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
  -d '{"isolation_mode": "ISOLATED"}' | jq .isolation_mode

# Bind or rebind; removals apply before additions.
curl -s -X PATCH "$LAKE/2.1/unity-catalog/bindings/catalog/demo" \
  -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
  -d "{\"add\": [{\"workspace_id\": \"$WS\", \"binding_type\": \"BINDING_TYPE_READ_ONLY\"}]}" | jq

curl -s "$LAKE/2.1/unity-catalog/bindings/catalog/demo" -H 'Authorization: Bearer dev:admin' | jq
```

Changing bindings needs `MANAGE` on the catalog. `MANAGE` on the catalog itself does not depend on reach, so its owner can always repair isolation and bindings from any workspace. Bindings are stored while the catalog is open but take effect only when it is isolated. Bindings exist for catalogs only in this phase.

## How it is enforced

The governance plane adds one contextual tuple to each OpenFGA check - the caller is in the calling workspace - and every catalog-tree check ends in the catalog's reach (or write reach) for that workspace. Isolation is therefore part of the same check as the privilege, not a separate filter in a handler. The query gateway sends the same tuple.

## Next steps

- [Tutorials](/get-started/tutorials/#isolate-a-catalog-to-two-workspaces) - isolate a catalog step by step.
- [Accounts and workspaces](/guides/admin/accounts-and-workspaces/) - workspace administration.
- [Privileges reference](/reference/generated/privileges/#workspace-bindings) - the binding rules as specified.
