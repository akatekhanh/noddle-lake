---
title: Connect DuckDB
description: Attach the catalog from DuckDB 2.0 with vended credentials, and run SQL through the platform's own worker.
---

DuckDB connects to the metastore's Iceberg REST catalog with no plugin of ours. Iceberg `ATTACH` to the endpoint works unchanged - a phase-1 exit test checks it.

## From your own DuckDB

Use the DuckDB 2.0 client. Your DuckDB is an **external engine**, so besides `SELECT` (and `MODIFY` to write) you need `EXTERNAL USE SCHEMA` on the schema, granted by the catalog owner.

```sql
INSTALL iceberg;
LOAD iceberg;

CREATE SECRET lake_token (TYPE ICEBERG, TOKEN 'dev:alice');

ATTACH 'demo' AS lake (
  TYPE ICEBERG,
  SECRET lake_token,
  ENDPOINT 'http://127.0.0.1:8480/api/2.1/unity-catalog/iceberg',
  ACCESS_DELEGATION_MODE 'vended_credentials'
);

SHOW ALL TABLES;
SELECT * FROM lake.sales.orders LIMIT 10;
INSERT INTO lake.sales.orders VALUES (10, 'sprocket', 3.0);
```

- `'demo'` is the warehouse: the Unity Catalog catalog name.
- `ENDPOINT` is the metastore base URL plus `/api/2.1/unity-catalog/iceberg`. DuckDB calls `/v1/config` under it.
- `ACCESS_DELEGATION_MODE 'vended_credentials'` makes DuckDB use the per-table credentials from `loadTable`. Do not create an S3 secret: the storage endpoint, region and path style come from the catalog too (R-02).
- `CREATE SECRET` without `PERSISTENT` keeps the token in memory only.

What DuckDB can do is what your token's principal may do. A table you may not `SELECT` fails to load; writes need `MODIFY`; creating tables needs `CREATE TABLE`.

## With the platform worker

`lake-worker` is the DuckDB process the agent runs for every job. You can run it directly to test SQL exactly as a job would run it:

```sh
LAKE_TOKEN=devjob:alice target/release/lake-worker \
  --endpoint http://127.0.0.1:8480/api/2.1/unity-catalog/iceberg \
  --catalog demo \
  --sql "SELECT item, sum(amount) AS total FROM lake.sales.orders GROUP BY item"
```

It prints its results as JSON lines on standard output. The `devjob:` token makes it an internal caller acting for `alice`, so it needs no `EXTERNAL USE SCHEMA`. Useful flags (all but `--sql` can also come from `LAKE_WORKER_*` variables, e.g. `LAKE_WORKER_TRANSACTION=1`):

| Flag | Effect |
| --- | --- |
| `--sql` (repeatable) | Statements to run, in order. |
| `--transaction` | Run all statements in one transaction, one Iceberg commit. |
| `--max-attempts`, `--backoff-ms` | Retry a commit rejected by a concurrent writer. |
| `--alias` | Attach name (default `lake`). |
| `--extension-dir` | Use pre-staged DuckDB extensions. |
| `--keep-external-access` | Skip turning external access off (diagnostics only). |

The worker turns on a lockdown after attaching: external access off (only storage stays reachable), configuration locked, no persistent secrets, explicit extension loading. A `read_csv('/etc/hosts')` or a `SET enable_external_access = true` fails. Build it in release mode.

## Next steps

- [Iceberg REST catalog](/develop/iceberg-rest-catalog/) - the endpoints DuckDB calls.
- [Authentication](/develop/authentication/) - `dev:` and `devjob:` tokens.
- [Storage credentials](/guides/governance/storage-credentials/) - what vended credentials allow.
