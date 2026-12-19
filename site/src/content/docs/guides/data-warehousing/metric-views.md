---
title: Metric views
description: Define dimensions and measures once over a table and its joins, then query them on any SQL warehouse with MEASURE().
---

A **metric view** is a catalog object that holds a YAML definition of a source table, the tables it joins, a filter, **dimensions** (what you group by) and **measures** (aggregates). It lives in a schema next to tables and views, so `catalog.schema.name` addresses it, listings show it with the table type `METRIC_VIEW`, and grants on it work as on a table.

Everyone who queries the metric view gets the same definition of `revenue` or `active customers`, instead of each query repeating its own `SUM(...)` and joins.

## Write a definition

```yaml
version: 0.1
source: main.sales.orders
filter: source.status <> 'cancelled'
joins:
  - name: customers
    source: main.sales.customers
    on: source.customer_id = customers.id
    joins:
      - name: regions
        source: main.ref.regions
        using: [region_id]
dimensions:
  - name: region
    expr: regions.name
    comment: Sales region of the customer
    synonyms: [area, territory]
  - name: order_month
    expr: date_trunc('month', source.ordered_at)
measures:
  - name: revenue
    expr: SUM(source.amount)
    comment: Gross revenue
    format: currency:USD
  - name: orders
    expr: COUNT(DISTINCT source.id)
  - name: avg_ticket
    expr: SUM(source.amount) / NULLIF(COUNT(*), 0)
```

| Field | Meaning |
| --- | --- |
| `version` | `0.1`. |
| `source` | A three-part table name, or one `SELECT` whose tables are named in three parts. Its columns are qualified with `source`. |
| `filter` | Optional boolean expression every query over the view applies. |
| `joins` | Star or snowflake joins: `name`, `source`, and exactly one of `on` or `using`. Nested `joins` may name their parent. Joins are left outer joins. |
| `dimensions` | `name`, `expr` (no aggregate), optional `comment` and `synonyms`. |
| `measures` | `name`, `expr` (an aggregate), optional `comment`, `synonyms` and `format` (`number`, `percent` or `currency:<ISO code>`). |

Names are identifiers and unique across dimensions, measures and joins. A qualified column must name `source` or a declared join. Subqueries and window functions are not allowed in expressions; add the table as a join instead. Every problem is reported with its YAML path (for example `measures[1].expr`), both by the console's editor and by `POST /api/2.1/unity-catalog/metric-views/validate`.

## Create one

In **Catalog**, open a table and choose **Create metric view**. The draft is filled in from the table's columns - numeric columns become `sum_` and `avg_` measures, the others dimensions, plus a row count - and validated as you edit. You need `CREATE TABLE` on the target schema and `SELECT` on every table the definition reads; the button says which one is missing when you lack it.

Through the API:

```sh
curl -s -X POST http://127.0.0.1:8480/api/2.1/unity-catalog/metric-views \
  -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"catalog_name": "main", "schema_name": "sales", "name": "sales_metrics", "definition": "<the YAML>"}'
```

You own the metric view you create. Changing its definition needs `MANAGE` (owners hold it) and `SELECT` on every table of the new definition; deleting it needs `MANAGE`. The metric view page has an **Overview** (dimensions and measures with their comments and synonyms), the **Definition** editor with a **Preview** that runs a sample query on a warehouse you choose, and **Permissions**.

## Query it

Name dimensions as columns and measures with `MEASURE()`, and group by the dimensions:

```sql
SELECT region, MEASURE(revenue), MEASURE(avg_ticket) AS ticket
FROM main.sales.sales_metrics
WHERE order_month >= DATE '2026-01-01'
GROUP BY ALL
ORDER BY revenue DESC;
```

The SQL warehouse expands the query into plain SQL over the sources before it runs: dimensions and measures become their expressions, the joins are added and the view's filter is combined with your `WHERE`. The SQL editor completes `MEASURE(` with the view's measures and offers its dimensions as columns.

A metric view must be the only relation of the `SELECT` that reads it; to combine it with other tables, query it in a CTE or subquery and join the result. `SELECT *`, a measure named without `MEASURE()`, and an unknown dimension or measure are refused with `INVALID_PARAMETER_VALUE` naming it.

## Who sees what

A metric view runs with the **caller's rights**. Querying it needs `SELECT` on the metric view, and every source is read as you: `USE CATALOG`, `USE SCHEMA` and `SELECT` on each source, and their row filters and column masks, apply exactly as if you had queried the sources yourself. A source whose row filter or column mask applies to you is refused on a SQL warehouse, as a direct read of it is; a source in a foreign catalog is read through its policy rewrite. A metric view never lends its owner's access - it shapes what you read, it does not widen it.

The definition is metadata kept by the control plane; the rows a query returns go from the warehouse in your data plane to you, never through the control plane. The tables a definition reads are kept with it for lineage.

## Next steps

- [SQL editor](/guides/data-warehousing/sql-editor/)
- [Query with SQL](/guides/data-warehousing/query-with-sql/)
- [Privileges and ownership](/guides/governance/privileges-and-ownership/)
