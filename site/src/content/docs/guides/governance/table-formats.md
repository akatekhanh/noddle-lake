---
title: Table formats
description: Which engine may read and write Iceberg, Delta and Hudi tables, and how the catalog enforces it.
---

:::note[Planned enforcement]
The matrix below is decided (ADR-030) and specified in the contracts. The catalog does not enforce it yet; the acceptance test AC-FMT-01 is planned. Today only Iceberg tables are served.
:::

Support for a format depends on the engine: Spark handles Delta and Hudi itself, DuckDB and Trino do not handle all of them. The catalog is where this is decided, because every engine reaches tables only through it, with short-lived vended credentials.

## Managed tables are Iceberg

A managed table is always Iceberg (ADR-013). Delta and Hudi tables are **external**: created or registered through the Unity Catalog `createTable` call on an [external location](/guides/governance/storage-credentials/), never managed.

## What each engine may do

| Engine | Iceberg | Delta | Hudi |
| --- | --- | --- | --- |
| DuckDB (native) | read, write | read | none |
| Spark (attached) | read, write | read, write as the writer engine | read, write as the writer engine |
| Trino (attached) | read, write | none | none |
| ClickHouse (serving) | read | read | read (copy-on-write tables only) |

Engines are described in [Computes and engines](/guides/compute/computes-and-engines/). Trino's open-source Delta and Hudi connectors need a Hive or Glue metastore, which the platform does not serve.

## One writer engine

Until the metastore serves Delta catalog-managed commits, each Delta or Hudi table has one **writer engine**, set as a table property at creation. Every other engine reads it only; two engines never write the same table.

## How it is enforced

The catalog knows the calling engine from the compute principal. Where it vends credentials and accepts table changes:

- an operation outside the matrix is refused with `FAILED_PRECONDITION`, naming the engine and the format;
- credentials for a format the engine may not write are vended as read-only;
- a table with an active row filter or column mask is read only through its mart, whatever its format.

## Next steps

- [Catalog model](/guides/governance/catalog-model/) - managed, system and foreign catalogs.
- [Privileges and ownership](/guides/governance/privileges-and-ownership/) - the grants that apply to every format.
