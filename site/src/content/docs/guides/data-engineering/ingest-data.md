---
title: Ingest data
description: Planned - connectors that land data from databases, files and APIs in the raw layer.
---

:::caution[Planned]
Ingestion is designed but not built, and no rollout phase schedules it yet (`architecture.yaml#rollout` covers phases 1 to 3). Today data enters the lake through SQL: a [SQL job](/guides/data-engineering/transform-with-sql/) or your own DuckDB with [vended credentials](/develop/connect-duckdb/).
:::

## Intended design

Ingestion (`CAP-INGEST`) connects databases, files, spreadsheets, documents and APIs and lands their data in the raw layer with source-neutral types. An ingest run is a job of kind `ingest` - the kind already exists in the job API, but no agent runs it yet - so it follows the same lifecycle as every other job: recorded `pending`, claimed and run by a data-plane agent. Only the data plane connects to customer sources; the control and governance planes never do (P-EGRESS-01). Source connections are meant to become `connection` securables in the catalog, governed by `CREATE CONNECTION` and `USE CONNECTION`.

## What works today

- Create Iceberg tables through the [Iceberg REST catalog](/develop/iceberg-rest-catalog/).
- Load data with `INSERT ... SELECT` in a [SQL job](/guides/data-engineering/jobs-and-schedules/), for example from data generated in DuckDB.
- Write from an external engine that holds `MODIFY` and `EXTERNAL USE SCHEMA`.

DuckDB jobs run with external access off after the catalog is attached, so a job cannot read local files or arbitrary URLs.

## Next steps

- [Transform with SQL](/guides/data-engineering/transform-with-sql/) - write tables with SQL jobs today.
- [Connect DuckDB](/develop/connect-duckdb/) - load data from your own DuckDB.
- [Network and the data-plane agent](/guides/security/network-and-the-data-plane-agent/) - why only the data plane reaches sources.
