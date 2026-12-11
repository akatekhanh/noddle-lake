---
title: Connect Spark and PyIceberg
description: Point Spark or PyIceberg at the Iceberg REST catalog - the settings, and what is verified so far.
---

Spark and PyIceberg use the same Iceberg REST endpoint as DuckDB. The metastore implements the standard protocol, so any Iceberg REST client should work; only DuckDB is covered by tests so far.

:::caution[Not yet verified]
P-UC-01 (proposed) calls for a contract suite that runs DuckDB, Spark, PyIceberg and ClickHouse against the API. Only DuckDB runs in the test suite today. Treat the settings below as the expected configuration, not a tested one.
:::

## The settings any Iceberg REST client needs

| Setting | Value |
| --- | --- |
| Catalog type | REST |
| URI | `http://127.0.0.1:8480/api/2.1/unity-catalog/iceberg` |
| Warehouse | the Unity Catalog catalog name, e.g. `demo` |
| Token | a platform token, e.g. `dev:alice` (sent as `Authorization: Bearer`) |
| Header | `X-Iceberg-Access-Delegation: vended-credentials` |

The client receives the URL prefix from `GET /v1/config?warehouse=<catalog>`, and per-table storage settings (`s3.endpoint`, `s3.path-style-access`, `s3.region` and temporary keys) from `loadTable`. Configure no storage keys of your own.

## Privileges

Spark and PyIceberg with your token are external engines: they need `EXTERNAL USE SCHEMA` on the schema, besides `USE CATALOG`, `USE SCHEMA` and `SELECT` or `MODIFY`, before the catalog vends credentials (AC-PERM-08).

## Limits

- One namespace level: a namespace is a Unity Catalog schema.
- Managed Iceberg tables only; views are not served.
- `transactions/commit` is served; see the [Iceberg REST catalog](/develop/iceberg-rest-catalog/) page for every endpoint.

## Next steps

- [Iceberg REST catalog](/develop/iceberg-rest-catalog/) - the endpoints these clients call.
- [Connect DuckDB](/develop/connect-duckdb/) - the tested client.
- [Privileges and ownership](/guides/governance/privileges-and-ownership/#external-engines) - external engine rules.
