---
title: Quality monitors
description: Profile a table and track drift over time - snapshot, time series and inference log monitors, their profile and drift metrics tables, refreshes and schedules.
---

A **quality monitor** profiles one table and tracks how it drifts. Each refresh computes profile metrics (counts, nulls, distributions) and drift metrics (how a window differs from the previous one or from a baseline table) and merges them into two ordinary catalog tables you query with SQL. A table has at most one monitor.

## Modes

| Mode | Use it for | Needs |
| --- | --- | --- |
| `snapshot` | A table you profile as a whole at each refresh | Nothing else |
| `time_series` | Rows with a timestamp, bucketed into windows | A date or timestamp column and one to three granularities: `1 hour`, `1 day`, `1 week` |
| `inference_log` | A model's requests and predictions - an [inference table](/guides/ai/ai-gateway/#inference-tables) or any table of predictions | As `time_series`, plus a model id column, a prediction column and a problem type (`classification` or `regression`); optionally a label column, a latency column (ms) and up to four token count columns |

Every mode can also take:

- **Columns** to profile; empty means every column of a supported type.
- **Slicing expressions** - row-level SQL expressions such as `region` or `amount > 100`; each distinct value is a slice besides the whole table.
- A **baseline table** in the same catalog with the monitored columns; drift against it is computed for the whole table.
- **Custom metrics** - a name and one aggregate expression, for example `avg(amount) / nullif(max(amount), 0)`.
- **Alert thresholds** - a metric, `gt` or `lt`, a value and optionally a column. The console flags metric windows past them; notifications are not sent yet.
- A **schedule** - a cron expression with a timezone, pausable.

Slicing expressions and custom metrics are single SQL expressions over the table's own unqualified columns: no subquery, window, qualified name, table function, AI function or file reader. A custom metric must aggregate and a slicing expression must not.

## Who can do what

| Action | Needs |
| --- | --- |
| Create a monitor | `MANAGE` on the table (its owner holds it) and `CREATE TABLE` on the output schema |
| Change, delete or refresh it | `MANAGE` on the table |
| See it and its refresh history | `READ METADATA` on the table |
| Read its metrics | `SELECT` on the metric tables |

The output schema and the baseline table must be in the table's catalog, and the output schema is fixed at creation. The creator owns the monitor and both metric tables.

## Create one in the console

Open a table in **Catalog** and choose the **Quality** tab. With no monitor, **Create monitor** asks for the mode and its columns, the output schema, slicing, custom metrics, baseline, alerts and schedule. Once it exists, the tab shows its summary, the monitored columns with their class (numeric, categorical or other), the refresh history and **Refresh now**, which is disabled with the reason while another refresh is active or when you lack `MANAGE`.

## Metric tables

Creating a monitor creates two empty tables in the output schema:

- **`<table>_profile_metrics`** - per granularity, window, slice and column: count, nulls, null fraction and distinct count; for numeric columns min, max, mean, standard deviation and the 5th, 25th, 50th, 75th and 95th percentiles; for categorical columns the ten most frequent values. Plus a table row (row count), a row per custom metric and, for `inference_log`, model rows: accuracy and macro precision and recall (classification) or MAE and RMSE (regression) over labelled rows, mean latency and mean tokens. Model ids are a slice of their own.
- **`<table>_drift_metrics`** - per granularity, window, slice and column, against the previous window (`time_series`, `inference_log`) and against the baseline (whole-table slice): PSI, Jensen-Shannon distance and the chi-squared statistic for categorical columns (values past the 20 most frequent pooled); PSI and the Kolmogorov-Smirnov statistic over the reference's deciles and the Wasserstein distance from ten quantiles for numeric columns; the mean and null fraction deltas for both. A `snapshot` monitor compares each snapshot's mean, null fraction and count with the previous snapshot.

They are ordinary tables: grant `SELECT` on them like any table, query them in the SQL editor or build a [dashboard](/guides/data-warehousing/dashboards/) on them, and drop them with the table operations. Deleting the monitor keeps them.

## Refreshes and schedules

A refresh is two SQL jobs, profile then drift, on the workspace's default compute, running **as the monitor's owner**: `SELECT` on the table and the baseline and `MODIFY` on the metric tables are checked as the owner, and row filters and column masks apply as to any job. The SQL is rendered from the definition and the table's current schema only.

- **Incremental.** The latest window already written is recomputed with every later one; earlier windows are kept. Rows are merged by their key, so running a refresh again changes nothing.
- **One at a time.** Asking for a refresh while another is pending or running is `FAILED_PRECONDITION`; a schedule slot that finds one active is skipped.
- **State.** A refresh is `pending`, `running`, `succeeded` (both jobs succeeded), `failed` or `cancelled` (when a job is). Its jobs appear in **Jobs** too.
- **Schedule.** With a schedule, the first refresh runs at the next slot; without one, refresh by hand. Pausing stops the slots; a changed schedule is re-armed.

## Through the API

```sh
curl -s -X POST http://localhost:8480/api/2.1/unity-catalog/tables/main.sales.orders/monitor \
  -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"output_schema_name": "monitoring",
       "time_series": {"timestamp_col": "ordered_at", "granularities": ["1 day"]},
       "slicing_exprs": ["region"],
       "custom_metrics": [{"name": "avg_ticket", "definition": "avg(amount)"}],
       "alerts": [{"metric": "psi", "column": "amount", "comparison": "gt", "threshold": 0.2}],
       "schedule": {"cron": "0 6 * * *", "timezone": "UTC"}}'
```

| Operation | Path |
| --- | --- |
| Create, read, replace, delete | `POST`, `GET`, `PUT`, `DELETE /api/2.1/unity-catalog/tables/{full_name}/monitor` |
| Refresh now | `POST .../monitor/refreshes` |
| Refresh history (newest 100) | `GET .../monitor/refreshes` |

An invalid definition is `INVALID_PARAMETER_VALUE` naming the field; a second monitor on a table is `ALREADY_EXISTS`. A refresh is queued from the monitor's workspace.

## Where data lives

The control plane keeps the definition and the refresh history (states and job ids). The refresh jobs run in the workspace's data plane, and the metric tables live in your lake; metric rows are read through a SQL warehouse and never pass through the control plane. In hybrid and BYOC they stay in your account.

## Next steps

- [Data quality](/guides/data-engineering/data-quality/) - rule-based checks.
- [Jobs and schedules](/guides/data-engineering/jobs-and-schedules/) - the jobs a refresh runs.
- [AI gateway](/guides/ai/ai-gateway/#inference-tables) - inference tables to monitor with `inference_log`.
