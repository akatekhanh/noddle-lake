---
title: Tutorials
description: Two short walkthroughs on the local stack - isolate a catalog to workspaces, and grant access through a SCIM group.
---

Both tutorials continue from the [Quickstart](/get-started/quickstart-local-stack/): the metastore runs on `127.0.0.1:8480`, the catalog `demo` with schema `sales` and table `orders` exists, `admin` owns the catalog and `alice` owns the table. Set the base URL first:

```sh
LAKE=http://127.0.0.1:8480/api
```

## Isolate a catalog to two workspaces

By default a catalog is `OPEN`: reachable from every workspace of the metastore. Here you create an `analytics` workspace, give `bob` read access that works only from there, and make the binding read-only.

1. Create the workspace as an account admin (`LAKE_ACCOUNT_ADMINS`, which defaults to the metastore admins):

   ```sh
   WS=$(curl -s -X POST "$LAKE/1.0/lake/workspaces" \
     -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
     -d '{"name": "analytics"}' | jq -r .id)
   ```

   Its creator becomes `WORKSPACE_ADMIN`.

2. Make `bob` a member:

   ```sh
   curl -s -X PATCH "$LAKE/1.0/lake/workspaces/$WS/members" \
     -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
     -d '{"changes": [{"principal": "bob", "add": ["MEMBER"]}]}' | jq
   ```

3. Grant `bob` read access on the catalog:

   ```sh
   curl -s -X PATCH "$LAKE/2.1/unity-catalog/permissions/catalog/demo" \
     -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
     -d '{"changes": [{"principal": "bob", "add": ["USE CATALOG", "USE SCHEMA", "SELECT"]}]}' > /dev/null
   ```

4. Isolate the catalog. With no bindings yet, the calling workspace (`default`, since the token has no `@workspace` suffix) is bound read-write first, so the owner keeps access:

   ```sh
   curl -s -X PATCH "$LAKE/2.1/unity-catalog/catalogs/demo" \
     -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
     -d '{"isolation_mode": "ISOLATED"}' | jq .isolation_mode
   ```

5. A development token picks the calling workspace with `@<workspace-name>`. From `analytics`, which is not bound yet, `bob` is denied despite his grants:

   ```sh
   curl -s -o /dev/null -w '%{http_code}\n' "$LAKE/2.1/unity-catalog/tables/demo.sales.orders" \
     -H 'Authorization: Bearer dev:bob@analytics'
   ```

   Expect `403`.

6. Bind `analytics` read-only and try again:

   ```sh
   curl -s -X PATCH "$LAKE/2.1/unity-catalog/bindings/catalog/demo" \
     -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
     -d "{\"add\": [{\"workspace_id\": \"$WS\", \"binding_type\": \"BINDING_TYPE_READ_ONLY\"}]}" | jq

   curl -s -o /dev/null -w '%{http_code}\n' "$LAKE/2.1/unity-catalog/tables/demo.sales.orders" \
     -H 'Authorization: Bearer dev:bob@analytics'
   ```

   Expect `200`. A read-only binding blocks every write from that workspace, even for a principal holding `MODIFY`.

To undo, set `"isolation_mode": "OPEN"`; bindings only take effect while the catalog is isolated.

## Grant access through a group

Groups are account-level and managed through SCIM. Membership is read from the directory at check time, never from token claims, so removing a member revokes the group's grants on the next request.

1. Create a group with one member:

   ```sh
   GROUP=$(curl -s -X POST "$LAKE/2.0/preview/scim/v2/Groups" \
     -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
     -d '{"displayName": "analysts", "members": [{"value": "carol"}]}' | jq -r .id)
   ```

2. Grant the group read access. A group is named by its display name:

   ```sh
   curl -s -X PATCH "$LAKE/2.1/unity-catalog/permissions/catalog/demo" \
     -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
     -d '{"changes": [{"principal": "analysts", "add": ["USE CATALOG", "USE SCHEMA", "SELECT"]}]}' > /dev/null

   curl -s -o /dev/null -w '%{http_code}\n' "$LAKE/2.1/unity-catalog/tables/demo.sales.orders" \
     -H 'Authorization: Bearer dev:carol'
   ```

   Expect `200` (if you isolated the catalog above, `default` is still bound read-write).

3. Remove `carol` from the group and repeat the read:

   ```sh
   curl -s -X PATCH "$LAKE/2.0/preview/scim/v2/Groups/$GROUP" \
     -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
     -d '{"schemas": ["urn:ietf:params:scim:api:messages:2.0:PatchOp"], "Operations": [{"op": "remove", "path": "members[value eq \"carol\"]"}]}' | jq .members

   curl -s -o /dev/null -w '%{http_code}\n' "$LAKE/2.1/unity-catalog/tables/demo.sales.orders" \
     -H 'Authorization: Bearer dev:carol'
   ```

   Expect `403`.

## Next steps

- [Workspaces and bindings](/guides/governance/workspaces-and-bindings/) - the rules behind the first tutorial.
- [Users, groups and service principals](/guides/admin/users-groups-and-service-principals/) - the directory behind the second.
- [Privileges reference](/reference/generated/privileges/) - every privilege and where it applies.
