---
title: Iceberg REST catalog
description: The Iceberg REST endpoints the metastore serves, vended credentials, commits and errors.
---

The metastore implements the Apache Iceberg REST catalog protocol at `/api/2.1/unity-catalog/iceberg`. Engines create, load and commit tables here; the same tables appear in the Unity Catalog API.

## Mapping

| Iceberg | Unity Catalog |
| --- | --- |
| warehouse (`?warehouse=` on `/v1/config`) | catalog |
| namespace (one level) | schema |
| table | table |

`GET /v1/config?warehouse=demo` returns the URL prefix to use (`catalogs/demo`) and the list of supported endpoints.

## Endpoints

All paths are under `/api/2.1/unity-catalog/iceberg/v1`:

| Method | Path | Operation |
| --- | --- | --- |
| GET | `/config` | `icebergGetConfig` |
| GET, POST | `/catalogs/{catalog}/namespaces` | list, create namespaces |
| GET, HEAD | `/catalogs/{catalog}/namespaces/{schema}` | load, check a namespace |
| GET, POST | `/catalogs/{catalog}/namespaces/{schema}/tables` | list, create tables |
| GET, HEAD, POST, DELETE | `/catalogs/{catalog}/namespaces/{schema}/tables/{table}` | load, check, commit, drop |
| POST | `/catalogs/{catalog}/transactions/commit` | multi-table commit |

The checks each one makes are in the [REST API reference, iceberg section](/reference/generated/rest-api/#iceberg).

## Vended credentials

Send `X-Iceberg-Access-Delegation: vended-credentials` on `loadTable` (and `createTable`) to receive temporary storage credentials for that table's prefix. The response's `config` includes `s3.endpoint`, `s3.path-style-access`, `s3.region`, the key id, secret, session token and its expiry, so a client needs no storage configuration of its own (R-02). Write access in the credentials depends on `MODIFY`; external engines also need `EXTERNAL USE SCHEMA`.

```sh
curl -s http://127.0.0.1:8480/api/2.1/unity-catalog/iceberg/v1/catalogs/demo/namespaces/sales/tables/orders \
  -H 'Authorization: Bearer dev:alice' \
  -H 'X-Iceberg-Access-Delegation: vended-credentials' | jq '{location: ."metadata-location", config: (.config | keys)}'
```

## Commits

A commit carries Iceberg requirements and updates. The metastore checks the requirements against the current metadata and swaps the table's metadata pointer atomically; a commit made against a stale snapshot fails with `CommitFailedException` (409), and the client retries on the new state. `transactions/commit` applies several table changes together. Drop needs `MANAGE` on the table.

## Errors

Iceberg operations return the Iceberg error model, `{"error": {"message", "type", "code"}}`, with types such as `ForbiddenException` (403) and `NoSuchTableException` (404). See [Error codes](/reference/generated/error-codes/#iceberg-rest-errors).

## Next steps

- [Connect DuckDB](/develop/connect-duckdb/) - a client of these endpoints.
- [Connect Spark, PyIceberg and ClickHouse](/develop/connect-spark-and-pyiceberg/) - other clients, tested by the contract suite (P-UC-01).
- [Catalog model](/guides/governance/catalog-model/) - how Iceberg tables sit in the catalog.
