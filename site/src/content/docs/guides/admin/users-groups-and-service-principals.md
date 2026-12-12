---
title: Users, groups and service principals
description: Account-level users, service principals and groups, OAuth secrets for service principals, roles kept in rule sets, and entitlements per workspace assignment.
---

Identities live at the account level: users, service principals and groups. Grants, workspace assignments and permissions name one of them; workspace-local groups do not exist and cannot be granted. The same person in two accounts is two principals.

:::note[Status]
Groups and their members are served today. Users, service principals, their secrets, rule-set roles and entitlements are specified in the contract (phase 9) and built in the web console; the server answers them once the phase-9 backend ships.
:::

## Users

A user is identified by `userName`, an email address. Users come from the customer's identity provider through SCIM, or an account admin adds them through `/api/2.0/preview/scim/v2/Users`. Until ADR-016 is decided, development tokens name users directly (`dev:<name>`); see [Authentication](/develop/authentication/).

Deactivating a user (`active: false`) refuses their tokens at once. Their grants and ownerships stay until you reassign them.

## Service principals

A service principal is a non-human identity for jobs, apps and automation, identified by an `applicationId` (a UUID). It authenticates with OAuth client credentials only:

1. A manager of the service principal generates a client secret (`POST /api/1.0/lake/service-principals/{id}/secrets`). The response carries the value **once**; it is stored hashed and expires after 730 days by default.
2. Automation exchanges the application id and secret for an access token of at most one hour:

```sh
curl -s -X POST http://127.0.0.1:8480/api/1.0/lake/oauth/token \
  -d grant_type=client_credentials -d client_id="$APP_ID" -d client_secret="$SECRET" | jq '{token_type, expires_in}'
```

Listing secrets never returns values, only the last characters for recognition. Revoke a secret by deleting it.

## Groups

Groups are managed through SCIM at `/api/2.0/preview/scim/v2/Groups`. Account admins create, change and delete them; any authenticated caller can list and read them.

```sh
SCIM=http://127.0.0.1:8480/api/2.0/preview/scim/v2/Groups

# Create
curl -s -X POST "$SCIM" -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
  -d '{"displayName": "analysts", "members": [{"value": "carol"}, {"value": "dave"}]}' | jq '{id, displayName}'

# Add a member
curl -s -X PATCH "$SCIM/$GROUP" -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
  -d '{"schemas": ["urn:ietf:params:scim:api:messages:2.0:PatchOp"], "Operations": [{"op": "add", "path": "members", "value": [{"value": "erin"}]}]}' | jq '[.members[].value]'
```

`PATCH` supports `add`, `remove` and `replace` on `members` (including the `members[value eq "<name>"]` path) and on `displayName`. Errors use the SCIM error shape.

Two system groups exist: `account users` holds every user and service principal of the account and cannot be edited; each workspace's `admins` holds its workspace admins.

### Membership is read at check time

A token identifies a principal and nothing more (P-AUTHZ-03). Group membership comes from the directory when each check runs; group claims in a token are ignored. Removing someone from a group revokes the group's grants on their next request (AC-PERM-09), and deleting a group makes every grant that names it stop applying.

## Roles on groups and service principals

Who may manage an identity is a role on that identity, kept in its **rule set**. Roles are not a ladder: a manager does not hold the other role implicitly.

| Identity | Role | Allows |
|---|---|---|
| Group | `GROUP_MANAGER` | Change membership, delete the group, grant both roles on it |
| Group | `GROUP_ASSUMER` | Set a job's or workflow's run-as to the group (members hold it implicitly) |
| Service principal | `SERVICE_PRINCIPAL_MANAGER` | Manage the roles and the client secrets of the service principal |
| Service principal | `SERVICE_PRINCIPAL_USER` | Set a job's, workflow's or app's run-as to the service principal |

Account admins hold the manager role on every identity; the creator of a group or service principal holds its manager role.

A rule set is changed by read-modify-write: read it (`GET /api/1.0/lake/access-control/rule-sets?name=...`), change `grant_rules`, and `PUT` it back with the `etag` you read. If someone changed it in between, the server answers `409` and you start again from a fresh read. Rule-set names are `accounts/<account_id>/groups/<group_id>/ruleSets/default` and `accounts/<account_id>/servicePrincipals/<application_id>/ruleSets/default`; principals inside a rule are written `users/<name>`, `groups/<name>` or `servicePrincipals/<application_id>`.

## Entitlements per workspace

Assigning a principal to a workspace gives it entitlements there. A new assignment gets `WORKSPACE_ACCESS` and `SQL_ACCESS` unless the request names others; a principal needs at least one of `WORKSPACE_ACCESS`, `SQL_ACCESS` or `CONSUMER_ACCESS` to use the workspace at all. `ALLOW_COMPUTE_CREATE` lets it create computes within the compute policies it may use, and `WORKSPACE_ADMIN` makes it a workspace admin with every entitlement. Entitlements are inherited through groups. See [Workspace permissions](/guides/admin/workspace-permissions/).

## In the console

The **Identity** area of the account console has three tabs:

- **Users** - add a user by email, deactivate and reactivate.
- **Service principals** - create one; its panel shows the application id, generates secrets (the value appears once, in the dialog that created it), lists them without values, revokes them, and edits `SERVICE_PRINCIPAL_MANAGER` and `SERVICE_PRINCIPAL_USER` on its **Roles** tab.
- **Groups** - create and delete groups, add and remove members, and edit `GROUP_MANAGER` and `GROUP_ASSUMER` on the group's **Roles** tab.

When a role change collides with someone else's, the panel says so, shows the latest roles and lets you make the change again.

## Next steps

- [Workspace permissions](/guides/admin/workspace-permissions/) - assignments, entitlements and the permissions API.
- [Privileges and ownership](/guides/governance/privileges-and-ownership/) - grant to a group.
- [Authentication](/develop/authentication/) - tokens today and after ADR-016.
