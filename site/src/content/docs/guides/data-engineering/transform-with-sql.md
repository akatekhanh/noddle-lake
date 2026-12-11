---
title: Transform with SQL
description: Run DuckDB SQL against catalog tables as a job, with commits through the Iceberg REST catalog.
---

A transform is a `sql` job: DuckDB SQL that runs in the data plane, in its own DuckDB worker, as the job's run-as principal. It reads and writes Iceberg tables through the catalog, so every statement is subject to the same privileges as any other caller.

## Write a transform

Submit the statements as the job's payload. The worker attaches the payload's `catalog` as `lake`, so tables are named `lake.<schema>.<table>`:

```sh
curl -s -X POST http://127.0.0.1:8480/api/1.0/lake/jobs \
  -H 'Authorization: Bearer dev:alice' -H 'Content-Type: application/json' \
  --data @- <<'JSON'
{
  "kind": "sql",
  "payload": {
    "catalog": "demo",
    "sql": "CREATE TABLE lake.sales.orders_by_item AS SELECT item, sum(amount) AS total FROM lake.sales.orders GROUP BY item"
  }
}
JSON
```

The job runs as `alice`. Creating `orders_by_item` needs `CREATE TABLE` on the schema; reading `orders` needs `SELECT`; writing needs `MODIFY`. If `alice` lacks one, the job fails with the catalog's error, just as her own call would.

## What a worker does

1. Applies DuckDB lockdown settings, loads the `parquet` and `iceberg` extensions explicitly (autoload is off) and refuses persistent secrets.
2. Creates an in-memory secret holding the job's short-lived catalog token and attaches the catalog with `ACCESS_DELEGATION_MODE 'vended_credentials'`. It sets no storage endpoint or keys: those come from the catalog per table.
3. Turns external access off and locks the configuration, leaving only storage reachable.
4. Runs the statements. A commit goes through Iceberg REST; the metastore applies it atomically and rejects one made against a stale snapshot.

Two concurrent `MERGE` statements on one table therefore never both apply blindly: one commits and the other is rejected. `lake-worker` can retry a rejected commit against the new snapshot (`--max-attempts`); the phase-1 exit test runs two concurrent merges that way and sees one commit and one retry. Workers started by an agent run each statement list once; a failed attempt is reported to the scheduler as the job's error.

## Layers

The intended layout is medallion layers - raw, staging, intermediate, mart - as schemas or catalogs (`CAP-TRANSFORM`). Nothing enforces the layout today; it is a naming convention you apply with schemas. Multi-step pipelines with dependencies between models are not built and are not scheduled in a phase yet.

## Limits today

- One job is one list of statements in one worker; there are no pipelines.
- DuckDB is single-node per job (ADR-006); there is no distributed engine.
- Managed tables only. External tables and Delta writes are not supported; Delta is meant to be read-only (ADR-013).
- In development, workers run as plain local processes. The per-job sandbox is ADR-020, still open.

## Next steps

- [Jobs and schedules](/guides/data-engineering/jobs-and-schedules/) - follow, cancel and retry jobs.
- [Serving marts](/guides/data-warehousing/serving-marts/) - publish a transformed table to ClickHouse.
- [Connect DuckDB](/develop/connect-duckdb/) - run the same SQL interactively first.
