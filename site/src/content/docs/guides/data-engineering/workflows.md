---
title: Workflows
description: Chain SQL and refresh tasks into a DAG, start it by hand, on a cron schedule or when a table changes, and repair failed runs.
---

:::note[Planned]
Workflows are specified in the contracts (phase 7) and the console area is built against them, but the API is not served yet. The operations below are listed under `x-planned-operations` in the [REST API reference](/reference/generated/rest-api/#workflows).
:::

A **workflow** is a definition: a set of tasks that depend on each other, a trigger, typed parameters and a few limits. Each time it starts you get a **workflow run**, and each task of that run runs as a [job](/guides/data-engineering/jobs-and-schedules/) on a compute. One schedule store in the scheduler holds every trigger.

## Tasks and dependencies

Tasks form a directed acyclic graph (DAG). Each task has a `key` (lowercase letters, digits, `_` and `-`, unique in the workflow), a `kind`, and the keys it `depends_on`. A cycle or a dependency on an unknown key is `INVALID_PARAMETER_VALUE`.

| Kind | What it runs |
|------|--------------|
| `sql` | SQL text, with an optional default `catalog` |
| `mart_refresh` | Refreshes a [mart](/guides/data-warehousing/serving-marts/) (`target_id`) |
| `synced_table_refresh` | Refreshes a [synced table](/guides/oltp/synced-tables/) |
| `change_feed_refresh` | Applies a change feed |
| `run_workflow` | Runs another workflow |

A task starts once every task it depends on has succeeded. `run_if` changes that: `all_done` starts it once its dependencies finished in any state, `at_least_one_failed` only if one of them failed - useful for clean-up or alerting tasks. A task whose dependency failed does not start.

Every task also has `max_retries`, `retry_delay_seconds` (default 60) and `timeout_seconds` (0 = none). A task that times out is failed and its running job cancelled. `compute_id` picks a job-pool compute; without one the workspace's default compute runs it.

## Run as

Every task runs as the workflow's **run-as** principal, so table access is checked as that principal, not as whoever clicked Run. The creator is the owner and the default run-as. Only the owner (`IS_OWNER`) may change run-as, and the new principal needs `CAN_USE` on every compute the tasks name.

## Triggers

- **Manual** - runs only when someone starts it.
- **Cron** - a 5-field cron (or Quartz-style, seconds first) with a `timezone` (default `UTC`). A paused schedule, or one missed while the scheduler was down, runs **once** on resume, never once per missed slot.
- **Table update** - runs after a new snapshot of any watched `catalog.schema.table` commits, at most once per `min_interval_seconds`.

`max_concurrent_runs` (default 1) bounds the runs of one workflow at a time. A trigger past it is not queued: it is recorded as a `skipped` run.

## Parameters

Parameters are typed (`string`, `long`, `double`, `boolean`, `date`, `timestamp`) with an optional default. SQL tasks use them as `:name`, and they are bound as literals - never concatenated into the SQL text. A manual run can override any of them.

## Create and run a workflow

```sh
LAKE=http://127.0.0.1:8480/api

WF=$(curl -s -X POST "$LAKE/1.0/lake/workflows" \
  -H 'Authorization: Bearer dev:alice' -H 'Content-Type: application/json' \
  -d '{"name": "nightly-sales",
       "tasks": [
         {"key": "load", "kind": "sql", "catalog": "demo",
          "sql": "INSERT INTO lake.sales.daily SELECT * FROM lake.sales.orders WHERE day = :day"},
         {"key": "serve", "kind": "mart_refresh", "target_id": "<mart id>", "depends_on": ["load"]}
       ],
       "trigger": {"kind": "cron", "cron": "0 6 * * *", "timezone": "Europe/Paris"},
       "parameters": [{"name": "day", "type": "date", "default": "2026-12-01"}]}' | jq -r .id)

curl -s -X POST "$LAKE/1.0/lake/workflows/$WF/runs" \
  -H 'Authorization: Bearer dev:alice' -H 'Content-Type: application/json' \
  -d '{"parameters": {"day": "2026-12-10"}}' | jq '{run_id, state, attempt}'
```

Pause or resume the trigger with `POST /1.0/lake/workflows/{id}/pause` and `{"paused": true}`.

## Runs and repair

A run's state is `queued`, `running`, `succeeded`, `failed`, `cancelled` or `skipped`, and so is each of its task runs. Each task run names the job that ran it (`job_id`), so its attempts, timing and errors are in the Jobs area too.

**Cancel** stops a run's queued and running tasks; downstream tasks are not started.

**Repair** re-runs a finished run's failed and cancelled tasks - or the tasks you list - and **everything downstream of them**, with the same parameters, as a new attempt of the same run. Tasks that already succeeded and are not downstream keep their results.

```sh
curl -s -X POST "$LAKE/1.0/lake/workflows/$WF/runs/$RUN/repair" \
  -H 'Authorization: Bearer dev:alice' -H 'Content-Type: application/json' \
  -d '{"tasks": ["load"]}' | jq '{state, attempt}'
```

## Permissions

A workflow is a workspace object with the ladder `CAN_VIEW` < `CAN_MANAGE_RUN` < `CAN_MANAGE` < `IS_OWNER`:

| Level | Allows |
|-------|--------|
| `CAN_VIEW` | See the workflow and its runs |
| `CAN_MANAGE_RUN` | Run now, cancel and repair runs |
| `CAN_MANAGE` | Change tasks, trigger, parameters and limits; pause and resume; manage permissions |
| `IS_OWNER` | Change run-as; delete the workflow |

Any workspace member may create a workflow. Every task run is a job that inherits the workflow's ACL. Grant levels with `PATCH /1.0/lake/workflows/{id}/permissions`, in the same change shape as [job permissions](/guides/data-engineering/jobs-and-schedules/#job-permissions); `IS_OWNER` cannot be granted.

## In the console

The **Workflows** area of the workspace console lists the workflows you can view with their trigger, next run, last run and owner, plus **Run now** and **Pause** / **Resume** where your level allows.

- **Create workflow** opens the editor: a task graph drawn left to right next to the task list, each task edited in a side panel (kind, dependencies, run condition, compute, SQL or target, retries and timeout). A dependency that would close a cycle is refused as you pick it. The trigger panel previews a cron in words and lists its next three run times in the chosen timezone.
- A workflow's page has a **Runs** tab with a run matrix (runs as columns, tasks as rows, one state cell per task run), a **Tasks** tab with the graph, **Settings**, and **Permissions** for `CAN_MANAGE` holders.
- A run's page colours the graph by task state - failures in red, everything else by icon and label - lists the task runs with attempt, duration and error, and opens a task's job in the Jobs panel. **Repair** shows which downstream tasks will re-run before you confirm.

## Next steps

- [Jobs and schedules](/guides/data-engineering/jobs-and-schedules/) - the jobs every task runs as.
- [Transform with SQL](/guides/data-engineering/transform-with-sql/) - what a `sql` task can do.
- [REST API: workflows](/reference/generated/rest-api/#workflows) - every workflow operation.
