---
title: Query with SQL
description: Query lake tables with DuckDB, and served marts with ClickHouse SQL through the query gateway.
---

There are two places to run a query, and they answer different needs.

| Where | Engine | Reads | Good for |
| --- | --- | --- | --- |
| Lake | DuckDB (your own, or a SQL job) | Iceberg tables, at any snapshot | Exploration, transforms, writes |
| Serving | ClickHouse, through the query gateway | Marts copied at a pinned snapshot | Dashboards, low-latency reads |

## Query lake tables with DuckDB

Attach the catalog from your own DuckDB with a token, then query with three-part names. External engines need `EXTERNAL USE SCHEMA` on the schema, in addition to `SELECT`, before the catalog hands them storage credentials:

```sql
ATTACH 'demo' AS lake (
  TYPE ICEBERG,
  SECRET lake_token,
  ENDPOINT 'http://127.0.0.1:8480/api/2.1/unity-catalog/iceberg',
  ACCESS_DELEGATION_MODE 'vended_credentials'
);
SELECT item, sum(amount) FROM lake.sales.orders GROUP BY item;
```

Iceberg time travel works as DuckDB supports it, for example `SELECT * FROM lake.sales.orders AT (VERSION => <snapshot-id>)`. Setup and options are in [Connect DuckDB](/develop/connect-duckdb/). For work that must run inside the data plane, submit the same SQL as a [SQL job](/guides/data-engineering/transform-with-sql/).

## Query marts through the gateway

The gateway runs one read-only ClickHouse `SELECT` over the marts of the token's workspace:

```sh
curl -s -X POST http://127.0.0.1:8485/api/1.0/lake/query \
  -H "Authorization: Bearer $DATA_TOKEN" -H 'Content-Type: application/json' \
  -d '{"sql": "SELECT item, sum(amount) AS total FROM orders_mart GROUP BY item ORDER BY total DESC", "max_rows": 100}'
```

The token comes from `createDataToken` (see [Dashboards and the query gateway](/guides/data-warehousing/dashboards-and-the-query-gateway/)). Name marts bare (`orders_mart`) or qualified with the workspace's database.

What the gateway accepts:

- exactly one statement, and it must be a query (`SELECT`, including CTEs and joins between marts);
- no table functions, no `SETTINGS` and no `FORMAT` clause;
- only tables that are marts of the calling workspace - anything else, including `system` tables, is `PERMISSION_DENIED`;
- `max_rows` from 1 to 10000, default 1000; `truncated` says whether rows were cut.

The statement is parsed, checked, and re-rendered from its syntax tree, so the SQL that runs is the SQL that was checked. Errors: a malformed or non-`SELECT` statement is `INVALID_PARAMETER_VALUE` (400); a bad or expired token is `UNAUTHENTICATED` (401); a mart whose source table you may not `SELECT` is `PERMISSION_DENIED` (403).

## In the console

The **SQL** area of the workspace console is a [SQL editor](/guides/data-warehousing/sql-editor/): it runs read-only statements over lake tables on a SQL warehouse, or queries over marts through the query gateway, with the same data token flow as above. Pick a mart in the marts pane to start from a `SELECT` on it. See [SQL in the tour](/get-started/tour-of-the-web-console/#sql).

## Next steps

- [Serving marts](/guides/data-warehousing/serving-marts/) - create and refresh the marts you query.
- [Connect DuckDB](/develop/connect-duckdb/) - attach the catalog from DuckDB.
- [Error codes](/reference/generated/error-codes/) - every error the API returns.
