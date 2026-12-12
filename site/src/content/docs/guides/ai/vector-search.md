---
title: Vector search
description: Vector search endpoints and indexes kept in sync with catalog tables, how to create an index, query it, and the grants involved.
---

**Vector search** finds the rows of a table closest in meaning to a query. An **index** is built from a source table and hosted on a **vector search endpoint**.

:::note[Status]
Vector search is specified in the contract (phase 10) and built in the web console's **Vector search** area; the server answers it once the phase-10 backend ships.
:::

## Endpoints

A vector search endpoint hosts indexes in the workspace's data plane. Its creator holds `CAN_MANAGE`; `CAN_USE` lets others create indexes on it. Deleting an endpoint deletes its indexes; source tables stay.

## Indexes

An index is a catalog object with a three-level name (`catalog.schema.index`), governed like a table. Creating one needs:

- `CAN_USE` on the endpoint,
- `CREATE TABLE` on the target schema,
- `SELECT` on the source table,
- `CAN_QUERY` on the embedding endpoint, when the index computes embeddings.

An index needs a **primary key** column and one of:

| Embeddings | What you give |
| --- | --- |
| Computed | A text column and a serving endpoint with an embeddings task |
| Precomputed | A vector column and its dimension |

An index on a table with a row filter or column mask is refused with `INVALID_PARAMETER_VALUE`, so an index never exposes rows a policy hides.

## Sync

Indexes follow the source table's snapshots (delta sync):

- **Triggered** - syncs when someone presses **Sync now** (`MANAGE` on the index).
- **Continuous** - syncs every new snapshot of the source.

An index's page shows its status, indexed rows and the last synced snapshot.

## Query

A query sends text (or a vector), the columns to return and how many rows (1 to 100) to the [AI gateway](/guides/ai/ai-gateway/), which answers with the nearest rows and their scores. It needs `SELECT` on the index, and results carry only the columns asked for. The rows come straight from the data plane to your browser (`AC-AI-04`).

## In the console

**Vector search** lists endpoints with state and index count. An endpoint opens in a side panel with its indexes, **Create index** and its permissions. The create-index panel picks the endpoint, location, name, source table, primary key, embedding source and sync mode. An index page has **Sync now**, **Delete** and a query box with a result table.
