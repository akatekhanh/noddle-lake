---
title: Jobs and schedules
description: Submit, follow and cancel jobs; how agents claim them under leases; what scheduling exists today.
---

A job is any long-running work: SQL transforms, serve copies, and later ingestion, quality scans and syncs. The control plane only records a job and returns; a data-plane agent claims and runs it (P-PLANE-01).

## Lifecycle

A job starts `pending` and ends `succeeded`, `failed` or `cancelled`. An agent moves it `pending` to `running` when it claims it; a running job whose lease expires goes back to `pending` with its attempt count kept. The full state machine, with who may make each transition, is in the [Glossary](/reference/generated/glossary/#job-states).

## Submit and follow a job

```sh
LAKE=http://127.0.0.1:8480/api

JOB=$(curl -s -X POST "$LAKE/1.0/lake/jobs" \
  -H 'Authorization: Bearer dev:alice' -H 'Content-Type: application/json' \
  -d '{"kind": "sql", "max_attempts": 3, "payload": {"catalog": "demo", "sql": "SELECT count(*) FROM lake.sales.orders"}}' \
  | jq -r .id)

curl -s "$LAKE/1.0/lake/jobs/$JOB" -H 'Authorization: Bearer dev:alice' \
  | jq '{status, attempt, max_attempts, claimed_by, lease_expires_at, error, result}'
```

`submitJob` answers `202` with the job. The caller becomes its owner (`IS_OWNER`) and its run-as principal: every table access during the run is checked as that principal, not as the agent. `result` is a small summary the agent reports; it never carries table data.

The job kinds agents run today are `sql` (payload `catalog` and `sql`) and `serve_copy` (queued by [marts](/guides/data-warehousing/serving-marts/)). The API accepts the other kinds - `ingest`, `transform`, `quality_scan`, `sync`, `export` - but no agent claims them yet, so they stay `pending`.

## Cancel a job

```sh
curl -s -X POST "$LAKE/1.0/lake/jobs/$JOB/cancel" -H 'Authorization: Bearer dev:alice' | jq .status
```

Only `pending` and `running` jobs can be cancelled. Cancelling needs `CAN_MANAGE_RUN` on the job, or workspace admin.

## Job permissions

Jobs are workspace objects with an ACL ladder: `CAN_VIEW`, `CAN_MANAGE_RUN`, `CAN_MANAGE`, `IS_OWNER`. Grant a level with the same change shape as catalog grants:

```sh
curl -s -X PATCH "$LAKE/1.0/lake/jobs/$JOB/permissions" \
  -H 'Authorization: Bearer dev:alice' -H 'Content-Type: application/json' \
  -d '{"changes": [{"principal": "bob", "add": ["CAN_VIEW"]}]}' | jq
```

`IS_OWNER` cannot be granted. See the [Privileges reference](/reference/generated/privileges/#workspace-object-acls).

## Agents, claims and leases

Each agent holds one outbound stream to the scheduler (`contracts/agent.proto`). The scheduler offers pending jobs; an agent claims one, and at most one claim wins. While running, the agent's heartbeat renews the job's lease (30 seconds by default, `LAKE_AGENT_LEASE_SECS`). If an agent dies, a sweeper returns its jobs to `pending` when their leases expire, and another agent finishes them. Retries stop at `max_attempts` (default 3, at most 100).

Each claimed job gets a short-lived catalog token (`job:<token>`, an HMAC over the run-as principal, workspace and job id, one hour by default via `LAKE_JOB_TOKEN_TTL_SECS`). The worker presents it to the catalog as an internal caller; the agent never acts with its own identity.

## Schedules

The scheduler component runs inside the metastore process in phase 2 and handles offers, claims, leases and the sweeper. Cron and dependency triggers, catch-up and a schedule store (`CAP-SCHEDULE`) are not built and are not in a rollout phase yet; trigger jobs from your own scheduler by calling `submitJob`.

## In the console

The **Jobs** area of the workspace console lists the runs you can view, newest first, with a state filter and paging. **Submit SQL job** picks a catalog and attaches it as `lake`. A run opens in a slide-over with its state timeline, attempts and result summary, a **Cancel** button while it is active, and a permissions tab for `CAN_MANAGE` holders. See [Jobs in the tour](/get-started/tour-of-the-web-console/#jobs).

## Next steps

- [Transform with SQL](/guides/data-engineering/transform-with-sql/) - what a `sql` job can do.
- [Network and the data-plane agent](/guides/security/network-and-the-data-plane-agent/) - how agents connect.
- [REST API: jobs](/reference/generated/rest-api/#jobs) - every job operation.
