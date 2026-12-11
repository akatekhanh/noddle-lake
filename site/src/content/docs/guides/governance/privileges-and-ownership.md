---
title: Privileges and ownership
description: Grant and revoke Unity Catalog privileges, how they inherit and combine, what owning a securable means, and row filters and column masks inside a table.
---

Privileges follow Databricks Unity Catalog semantics (ADR-003): the same names, the same inheritance, the same ownership rules. The complete matrix - which privilege applies to which securable type and what it requires - is generated in the [Privileges reference](/reference/generated/privileges/); this page shows how to use it.

## How a privilege takes effect

A privilege is effective only with usage on every ancestor. Reading `demo.sales.orders` needs:

- `SELECT` on the table, its schema or its catalog, and
- `USE SCHEMA` on `sales` (or on `demo`), and
- `USE CATALOG` on `demo`, and
- a calling workspace that may reach the catalog (see [Workspaces and bindings](/guides/governance/workspaces-and-bindings/)).

A grant on a catalog or schema covers its current and future children: `SELECT` on a catalog applies to tables created in it later (AC-PERM-02). `ALL PRIVILEGES` is one grant that expands at check time to every privilege that applies, except `MANAGE` and the `EXTERNAL USE` privileges.

## Grant and revoke

`updatePermissions` takes a list of changes; each adds and removes privileges for one principal (a user or a group display name):

```sh
curl -s -X PATCH http://127.0.0.1:8480/api/2.1/unity-catalog/permissions/schema/demo.sales \
  -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
  -d '{"changes": [
        {"principal": "analysts", "add": ["USE SCHEMA", "SELECT"]},
        {"principal": "bob", "remove": ["SELECT"]}
      ]}' | jq
```

Privileges are accepted with spaces (`USE SCHEMA`, canonical) or underscores (`USE_SCHEMA`, the Databricks spelling). A privilege that does not apply to the securable type is `INVALID_PARAMETER_VALUE`. The change and its authorization tuples commit in one transaction and reach OpenFGA before the response, so the next request from anyone sees it (AC-PERM-07).

Read grants with `getPermissions`. Callers holding `MANAGE` see every direct grant; others see only their own:

```sh
curl -s "http://127.0.0.1:8480/api/2.1/unity-catalog/permissions/catalog/demo" \
  -H 'Authorization: Bearer dev:admin' | jq '.privilege_assignments'
```

Phase 1 and 2 serve permissions on `metastore` (by id or name), `catalog`, `schema` and `table`.

## Who can grant

You can grant on a securable if you own it, hold `MANAGE` on it, own one of its containers, or are a metastore admin. `EXTERNAL USE SCHEMA` is stricter: only the catalog owner may grant it.

## Ownership

Every securable has exactly one owner - a user, a service principal or a group. The owner holds every privilege on the object itself, but ownership does not flow down: owning a catalog gives `MANAGE` over its tables (grant, transfer, drop) but no access to their data (AC-PERM-03). An owner can grant itself that access; that is an explicit, visible grant.

Transfer a catalog by setting its `owner` to a user or group name (here the `finance` catalog from [Catalog model](/guides/governance/catalog-model/#create-and-inspect)):

```sh
curl -s -X PATCH http://127.0.0.1:8480/api/2.1/unity-catalog/catalogs/finance \
  -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
  -d '{"owner": "carol"}' | jq .owner
```

The previous owner loses ownership. Metastore admins (`LAKE_METASTORE_ADMINS` in development) manage grants and ownership of any securable but have no data access by default.

## Row filters and column masks

Privileges decide whether a principal reads a table at all. A **row filter** decides which rows it sees, and a **column mask** decides what value it sees in a column. Both are policies stored in the metastore with the table (business-spec `policies`), compiled per principal by the policy layer and applied as a query rewrite - the one exception to "every decision is an OpenFGA check" (P-AUTHZ-01). A table has at most one row filter and at most one mask per column.

The operations - `getTablePolicies`, `setRowFilter`, `removeRowFilter`, `setColumnMask`, `removeColumnMask` and `resolvePolicies` - are in the [REST API reference](/reference/generated/rest-api/#policies).

### Who may set them

Setting, replacing, removing and reading a table's policies all need `MANAGE` on the table, which its owner holds. `SELECT` is not enough: a reader cannot see or change the policies that apply to it. A change applies to the caller's next query; nothing is cached (AC-POL-04).

### The expression language

A policy is a SQL expression over the table's own columns:

- a **row filter** is a boolean expression; a row is visible only when it evaluates to `TRUE`;
- a **column mask** is an expression of the column's type; the caller sees its result instead of the stored value.

Allowed: column names, literals, comparisons, `AND` / `OR` / `NOT`, `IN`, `IS [NOT] NULL`, `LIKE`, `CASE`, arithmetic, and two functions - `current_user()` and `is_account_group_member('<group>')`. Anything else - subqueries, other tables, other functions, unknown columns, a filter that is not boolean, a mask that changes the column's type - is refused with `INVALID_PARAMETER_VALUE` when you set the policy, so a stored policy always compiles. String literals may not contain a backslash. For example, `id IN (SELECT id FROM other)`, `upper(v) = 'X'` and `other = 1` are all refused.

`current_user()` and group membership are read from the directory at query time, never from the token (AC-PERM-09).

### Example

A table `customers (id, region, email, amount)` with a group `auditors`. The owner sets a filter - auditors see every row, everyone sees `eu`, and the user `analyst` also sees `apac` - and a mask that shows emails to auditors only:

```sh
curl -s -X PUT "http://127.0.0.1:8480/api/1.0/lake/tables/demo.sales.customers/row-filter" \
  -H 'Authorization: Bearer dev:alice' -H 'Content-Type: application/json' \
  --data @- <<'JSON' | jq .row_filter
{"expression": "is_account_group_member('auditors') OR region = 'eu' OR (region = 'apac' AND current_user() = 'analyst')"}
JSON

curl -s -X PUT "http://127.0.0.1:8480/api/1.0/lake/tables/demo.sales.customers/column-masks/email" \
  -H 'Authorization: Bearer dev:alice' -H 'Content-Type: application/json' \
  --data @- <<'JSON' | jq .column_masks
{"expression": "CASE WHEN is_account_group_member('auditors') THEN email ELSE '***' END"}
JSON
```

With four rows in `eu`, `us`, `apac` and `us`, `SELECT id, region, email FROM <mart> ORDER BY id` through the query gateway returns:

| Caller | Rows |
| --- | --- |
| `analyst` | `[1, "eu", "***"]`, `[3, "apac", "***"]` |
| a member of `auditors` | all four rows, with real emails |

Remove a policy with `DELETE` on the same path; removing one that does not exist succeeds.

### Nobody is exempt by role

Owners, `MANAGE` holders and metastore admins are filtered and masked like everyone else. An exemption is written into the expression, usually as `is_account_group_member('<group>') OR ...` for a filter or `CASE WHEN is_account_group_member('<group>') THEN <column> ELSE ... END` for a mask, so it is visible in the policy and changes with group membership.

### Inert policies

A policy is **inert** for a principal when it compiles, for that principal, to `TRUE` (a filter) or to the bare column (a mask): it changes nothing that principal sees. Compiling folds `current_user()` and `is_account_group_member()` to literals and folds constants, so `is_account_group_member('auditors') OR region = 'eu'` is inert for an auditor and a real filter for everyone else. Inert policies are left out of what the gateway receives, and they decide who may get storage credentials (below).

### How the query gateway applies them

On every query the [query gateway](/guides/data-warehousing/dashboards-and-the-query-gateway/) calls `resolvePolicies` with the caller's data token. The metastore answers, per mart source table, whether the caller may `SELECT` it and the row filter and masks compiled for that caller, as a dialect-neutral tree ([PolicyExpression](/reference/generated/rest-api/#policyexpression-schema)). The gateway then replaces every reference to the mart - in `FROM` and `JOIN`, in subqueries and CTEs - with a subquery that applies the masks and the filter (AC-POL-01). Because the caller's own `WHERE`, `GROUP BY` and `ORDER BY` run over that subquery, filtering or grouping on a masked column uses the masked value: an analyst who filters `email = 'a@x'` gets no rows (AC-POL-02).

The rewrite is built as a parsed syntax tree, never by joining strings, and never as ClickHouse row policies. A query whose CTE has the same name as a mart is refused rather than rewritten.

### Policies and storage credentials

A table with a policy is never readable through raw storage access unless the policy cannot matter:

- **External engines never** get storage credentials for it, even when every policy is inert for the caller; the response is `PERMISSION_DENIED` (AC-CRED-02, P-CRED-01). Query it through the platform instead.
- **Internal jobs** get them only when every policy on the table is inert for the job's run-as principal; otherwise `PERMISSION_DENIED` (AC-POL-03). This also covers the copy job of a mart and a [synced table](/guides/oltp/synced-tables/), which is refused outright for a source with a policy.

## External engines

An engine the platform does not run - your DuckDB, Spark or PyIceberg with your token - is an external caller. Besides the usual privileges it needs `EXTERNAL USE SCHEMA` on the schema before the catalog vends storage credentials, even if it owns the table or holds `ALL PRIVILEGES` (AC-PERM-08). Platform job workers acting for you are internal and do not need it. A table with a row filter or column mask is never vended to an external engine at all (see [Policies and storage credentials](#policies-and-storage-credentials)).

## In the console

Every catalog, schema and table in the **Catalog** area has a **Permissions** tab. **Grant** and the revoke controls show only when you effectively hold `MANAGE`; otherwise you see only your own grants. **Explain access** lists a principal's effective privileges with their sources. A table's **Policies** tab sets and removes the row filter and column masks. See [How permissions show](/get-started/tour-of-the-web-console/#how-permissions-show).

## Next steps

- [Privileges reference](/reference/generated/privileges/) - the full matrix and ownership rules.
- [Workspaces and bindings](/guides/governance/workspaces-and-bindings/) - the workspace side of every check.
- [Storage credentials](/guides/governance/storage-credentials/) - what a granted engine receives.
- [REST API: policies](/reference/generated/rest-api/#policies) - every row filter and column mask operation.
- [Quickstart: try a row filter](/get-started/quickstart-local-stack/#7-optional-try-a-row-filter) - two users, one mart, different rows.
