---
title: Users, groups and service principals
description: Account-level identities, SCIM groups, membership read at check time, and what exists before ADR-016 is decided.
---

Identities live at the account level: users, service principals and groups, provisioned by SCIM. Grants name a user or a group; workspace-local groups do not exist and cannot be granted.

## Users

Real users will come from the customer's identity provider, whose OIDC token is exchanged for a platform token (ADR-016, still open). Until that decision, a user is a name in a development token, `dev:<name>`, and needs no provisioning. See [Authentication](/develop/authentication/).

## Groups

Groups are managed through the SCIM 2.0 API at `/api/2.0/preview/scim/v2/Groups`. Account admins create, change and delete them; any authenticated caller can list and read them.

```sh
SCIM=http://127.0.0.1:8480/api/2.0/preview/scim/v2/Groups

# Create
curl -s -X POST "$SCIM" -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
  -d '{"displayName": "analysts", "members": [{"value": "carol"}, {"value": "dave"}]}' | jq '{id, displayName}'

# Find by name (only displayName eq is supported as a filter)
curl -s -G "$SCIM" --data-urlencode 'filter=displayName eq "analysts"' \
  -H 'Authorization: Bearer dev:admin' | jq '.Resources[] | {id, members}'

# Add a member
curl -s -X PATCH "$SCIM/$GROUP" -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
  -d '{"schemas": ["urn:ietf:params:scim:api:messages:2.0:PatchOp"], "Operations": [{"op": "add", "path": "members", "value": [{"value": "erin"}]}]}' | jq '[.members[].value]'

# Delete
curl -s -X DELETE "$SCIM/$GROUP" -H 'Authorization: Bearer dev:admin' -w '%{http_code}\n'
```

`PATCH` supports `add`, `remove` and `replace` on `members` (including the `members[value eq "<name>"]` path) and on `displayName`. Errors use the SCIM error shape.

## Membership is read at check time

A token identifies a principal and nothing more (P-AUTHZ-03). Group membership comes from the directory when each check runs; group claims in a token are ignored. So:

- adding someone to a group in a token claim changes nothing;
- removing someone from a group in the directory revokes the group's grants on their next request (AC-PERM-09);
- deleting a group makes every grant that names it stop applying.

Membership changes reach OpenFGA through the metastore's outbox before the SCIM call returns.

## Service principals

Service principals - identities for applications and automation - are planned with ADR-016, whose recommendation is OAuth client credentials from the same token service as users. They do not exist yet; use a development token name for automation in the meantime.

## In the console

The **Identity** area of the account console creates and deletes groups and adds or removes their members. There is no user directory yet, so you type principal names as free text. See [Identity in the tour](/get-started/tour-of-the-web-console/#identity).

## Next steps

- [Privileges and ownership](/guides/governance/privileges-and-ownership/) - grant to a group.
- [Tutorials](/get-started/tutorials/#grant-access-through-a-group) - group grants step by step.
- [Authentication](/develop/authentication/) - tokens today and after ADR-016.
