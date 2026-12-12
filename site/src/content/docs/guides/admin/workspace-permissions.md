---
title: Workspace permissions
description: Workspace assignments and entitlements, compute policies, secret scopes and personal access tokens, and the one permissions API for every workspace object.
---

Catalog objects are governed by grants (see [Privileges and ownership](/guides/governance/privileges-and-ownership/)). Objects that live in a workspace - jobs, workflows, computes, compute policies, secret scopes, tokens and others - are governed by access control lists instead: one ladder of levels per object type, where each level includes the ones before it.

:::note[Status]
Job, database instance, compute and workflow permissions are served today. Assignments with entitlements, compute policies, secret scopes, tokens and the generic permissions API are specified in the contract (phase 9) and built in the web console; the server answers them once the phase-9 backend ships.
:::

## Assignments and entitlements

A principal reaches a workspace through an **assignment** that carries entitlements:

| Entitlement | Lets the principal |
|---|---|
| `WORKSPACE_ACCESS` | Use the workspace console and its APIs |
| `SQL_ACCESS` | Use the SQL editor and query endpoints |
| `CONSUMER_ACCESS` | Read dashboards and apps shared with it |
| `ALLOW_COMPUTE_CREATE` | Create computes within the compute policies it may use |
| `WORKSPACE_ADMIN` | Administer the workspace; implies every other entitlement |

A principal needs at least one of the first three. Entitlements granted to a group apply to its members, so a user's **effective** entitlements are its direct ones plus those of its groups.

## The permissions API

Every workspace object type answers the same three operations under `/api/1.0/lake/permissions/{object_type}/{object_id}`:

- `GET` returns the ACL: direct entries and inherited ones, each inherited entry naming where it comes from (the workspace's admins, or a parent object).
- `PUT` replaces every direct entry with the list sent; `PATCH` only adds.
- `GET .../permission-levels` lists the levels of that object type with a description each.

Workspace admins hold the top level on every workspace object through inheritance; that entry cannot be removed. `IS_OWNER` is never set through `PUT` or `PATCH`: ownership moves only by transferring it.

```sh
curl -s -X PATCH http://127.0.0.1:8480/api/1.0/lake/permissions/secret-scopes/$SCOPE \
  -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
  -d '{"access_control_list": [{"principal": "analysts", "permission_level": "READ"}]}' | jq '.access_control_list'
```

## Compute policies

A compute policy limits what computes may be created under it: engines, size, workers and whether serverless is allowed. Only workspace admins create and edit policies; `CAN_USE` on a policy lets a principal with `ALLOW_COMPUTE_CREATE` create computes under it.

## Secret scopes

A secret scope holds named secrets for jobs and computes. Values live in the workspace's data plane and are never returned to the console or API callers; the control plane keeps names and ACLs. The ACL is scope-wide:

- `READ` reads secrets and lists keys.
- `WRITE` also puts and deletes secrets.
- `MANAGE` also changes the scope's ACL. The creator gets `MANAGE`.

## Personal access tokens

A token authenticates its owner to the workspace's APIs for a limited lifetime. Its value is returned once, when it is created, and only a hash is kept. The workspace's `tokens` object controls who may use them: `CAN_USE` creates and uses tokens, and `CAN_MANAGE` (workspace admins) lists and revokes anyone's.

## In the console

A workspace's **Settings** page has these tabs:

- **Members** - who is in the workspace.
- **Assignments** (admins) - one row per user, service principal or group with a checkbox per entitlement; inherited entitlements are marked, and `WORKSPACE_ADMIN` shows the others as implied.
- **Compute policies** - admins create and delete policies and grant `CAN_USE` from each policy's panel; members see the policies read-only.
- **Secret scopes** - create a scope, store secrets (the value field is cleared after each put and never shown), and edit the scope's ACL.
- **Tokens** - generate a token (shown once) and revoke your own; admins see every token and edit who may use tokens.
- **Audit log** (admins).

Each permissions panel lists direct entries you can remove and inherited entries with their source. Adding sends a `PATCH`; removing asks for confirmation and sends a `PUT` with every other direct entry.

## Next steps

- [Users, groups and service principals](/guides/admin/users-groups-and-service-principals/) - who can be assigned.
- [Accounts and workspaces](/guides/admin/accounts-and-workspaces/) - creating workspaces.
