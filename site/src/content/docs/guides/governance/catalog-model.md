---
title: Catalog model
description: The metastore, three-level names, securable types, managed Iceberg tables and the two APIs that expose them.
---

Every asset is a securable in one metastore, named `catalog.schema.object`. The metastore is the only source of truth for securables, ownership and grants; OpenFGA tuples and engine-side users are derived from it (P-SOT-02).

## Hierarchy

An account has one metastore (a phase-1 scope cut). Under it:

- **Catalogs** group schemas and carry the workspace isolation mode.
- **Schemas** group tables, views, volumes, functions and registered models.
- **Storage credentials**, **external locations** and **connections** hang directly off the metastore.

The full list of securable types and their parents is in the [Privileges reference](/reference/generated/privileges/#securable-hierarchy). Phase 1 and 2 serve catalogs, schemas and tables; the other types are specified but not served yet.

## The catalog is the one governance layer

Catalogs, schemas, tables, volumes, functions, models, connections and credentials are all governed here (ADR-004). Engines and data outside the lake are reached only through [connections and credentials](/guides/governance/storage-credentials/) that the catalog governs, so grants, ownership and audit apply to them too.

Catalogs come in three kinds:

| Kind | What it holds |
| --- | --- |
| Managed | Lake tables in the metastore's managed storage. Everything above. |
| System | The read-only `system` catalog of operational tables; see [System tables](/guides/admin/system-tables/). |
| Foreign | A read-only mirror of a database behind a connection, created with `CREATE FOREIGN CATALOG` on the connection. |

:::note[Federation is in progress]
Foreign catalogs on `POSTGRESQL` and `MYSQL` connections (ADR-032, AC-FED-01) are being built. The design reads them through DuckDB's Postgres and MySQL scanners attached read-only, with the connection's secret staying in the data plane and catalog grants (including row filters and column masks) applying as for managed tables. A workspace's serving marts and OLTP databases will surface the same way, as system-owned foreign catalogs. Until it ships, marts live in their own **Marts** area of the console and are not catalog objects.
:::

A **connection** names an external system - `POSTGRESQL`, `MYSQL`, `HTTP`, `OPENAI_COMPATIBLE` or `KAFKA` - with non-secret options; its secrets are stored in the data plane with `putConnectionSecrets`. Using a connection needs `USE CONNECTION`. See [Stream ingest](/guides/data-engineering/stream-ingest/) for a `KAFKA` example and [Table formats](/guides/governance/table-formats/) for what each engine may do with each format.

## Managed tables are Iceberg

Every managed table is an Iceberg table (ADR-013), created and committed through the Iceberg REST catalog and stored under the metastore's managed location in object storage. Delta is meant to be read-only, for external and registered tables, and is not served yet. External tables and external locations come after phase 2.

The metastore applies each commit atomically, as a compare-and-swap of the table's metadata pointer in its database (ADR-021, building the Iceberg catalog in the metastore by default). Snapshot expiry is the metastore's job; data writes and compaction run in DuckDB jobs.

## Two APIs over the same objects

| API | Base path | Used by |
| --- | --- | --- |
| Unity Catalog REST (OSS v0.8.0 subset) | `/api/2.1/unity-catalog` | Catalog administration, grants, temporary credentials |
| Iceberg REST catalog | `/api/2.1/unity-catalog/iceberg` | Engines: create, load and commit tables |
| Extensions | `/api/1.0/lake` | Jobs, workspaces, marts, data tokens |

A UC catalog is an Iceberg warehouse and a UC schema is a one-level Iceberg namespace, so `demo.sales.orders` is the same table in both. `getTable` on the UC side returns the columns of the table's current Iceberg schema.

## Create and inspect

```sh
LAKE=http://127.0.0.1:8480/api
AUTH='Authorization: Bearer dev:admin'

curl -s -X POST "$LAKE/2.1/unity-catalog/catalogs" -H "$AUTH" -H 'Content-Type: application/json' \
  -d '{"name": "finance", "comment": "Finance data"}' | jq '{name, owner, isolation_mode}'
curl -s "$LAKE/2.1/unity-catalog/catalogs" -H "$AUTH" | jq '[.catalogs[].name]'
curl -s "$LAKE/2.1/unity-catalog/schemas?catalog_name=finance" -H "$AUTH" | jq '[.schemas[].name]'
curl -s "$LAKE/2.1/unity-catalog/tables?catalog_name=demo&schema_name=sales" -H "$AUTH" | jq '[.tables[].name]'
```

The creator of a securable owns it. Lists return only what the caller may see and page with `max_results` and `page_token`; a page can be empty while `next_page_token` is still set, so page until it is absent (AC-LIST-01). A catalog you may not browse answers `NOT_FOUND`, not `PERMISSION_DENIED`, so names do not leak.

## Next steps

- [Privileges and ownership](/guides/governance/privileges-and-ownership/) - grant access to what you created.
- [Iceberg REST catalog](/develop/iceberg-rest-catalog/) - create and commit tables.
- [Unity Catalog API](/develop/unity-catalog-api/) - which UC operations exist and how they differ.
