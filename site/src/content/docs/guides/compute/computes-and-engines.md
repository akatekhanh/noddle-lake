---
title: Computes and engines
description: Job pools and SQL warehouses, the DuckDB, Spark and Trino engines, managed and attached computes, sizes, auto-stop, placement and who may do what.
---

A **compute** runs a workspace's jobs and queries (`CAP-COMPUTE`). Every job and every query runs on exactly one compute, and every compute reaches tables only through the catalog: Unity Catalog REST and Iceberg REST, with short-lived credentials scoped to the table's prefix. No engine ever holds a long-lived storage key.

:::note[Planned for phase 6]
The compute API is specified in the contract but not served yet. The web console's Compute area is built against it and shows data once the server ships. The operations are listed under [Planned operations](/reference/generated/rest-api/#planned-operations) in the REST API reference.
:::

## Kinds

| Kind | Runs |
| --- | --- |
| Job pool | Workflow tasks and submitted jobs; a worker starts per job. |
| SQL warehouse | Interactive SQL; workers stay warm while it runs. |

A workspace has a default compute: serverless where it is offered, otherwise a classic job pool.

## Engines

Engines plug into the catalog (ADR-027). A compute names one engine, fixed when it is created, and a kind that engine supports.

| Engine | Tier | Kinds | Run modes | Row filters and column masks |
| --- | --- | --- | --- | --- |
| DuckDB | Native, in every account and mode | Job pool, SQL warehouse | Managed | Enforced |
| Spark | Add-on | Job pool | Attached (managed later) | Read through marts |
| Trino | Add-on | SQL warehouse | Attached (managed later) | Read through marts |

Spark and Trino are add-ons that a platform admin enables per account. Creating or starting a compute of an engine the account has not enabled is `PERMISSION_DENIED`; the console shows such an engine locked. Disabling an add-on stops the account's computes of that engine and refuses new ones; their records, tables and grants stay.

An engine that does not enforce row filters and column masks reads a table that has them only through the table's mart, as any external engine does.

## Managed and attached

| Run mode | What it means |
| --- | --- |
| Managed | We run the engine in the workspace's data plane - ours in SaaS, the customer's in hybrid and BYOC - and start and stop it like any compute. |
| Attached | You run the engine on your own infrastructure and plug it into the catalog. We never connect to it; it calls the catalog with its compute principal's credentials. |

Managed Spark and Trino are not available yet (ADR-028 is open). Until it is decided, creating one is refused with `managed <engine> is not available yet`, and the console offers only attached for those engines.

### Connecting an attached compute

Creating an attached compute also creates its **compute principal**, a service principal owned by the compute. Its grants decide what the cluster can read and write: grant it `USE CATALOG`, `USE SCHEMA` and table privileges like any other principal.

The compute's **Connection** tab (operation `getComputeConnection`, `CAN_MANAGE`) shows the principal, its client id, the Unity Catalog and Iceberg REST URLs, the catalogs the principal can reach from this workspace, and the engine settings to paste:

- **Spark** - `spark.sql.catalog.<name>.*` properties, as `spark-defaults.conf` lines or `spark-submit --conf` flags.
- **Trino** - an Iceberg connector catalog file, saved as `etc/catalog/<name>.properties` on every node.

The settings never contain the secret; they carry a placeholder. The compute's owner rotates a secret (`rotateComputeSecret`), which is shown once and replaces the previous one at once.

## Size, workers and auto-stop

`size` scales one worker; `max_workers` scales out jobs. At most `max_workers` jobs of one compute run at once; more wait in `pending`, in submit order.

| Size | Threads | Memory |
| --- | --- | --- |
| 2X-Small | 2 | 4 GB |
| X-Small | 4 | 8 GB |
| Small | 8 | 16 GB |
| Medium | 16 | 32 GB |
| Large | 32 | 64 GB |

A managed compute starts on its first job or query and stops after `auto_stop_minutes` idle (`0` never stops). A job waiting for a starting compute stays pending. Resizing a running compute applies on its next worker. An attached compute has no start or stop: its state follows its cluster's heartbeats.

## Placement

| Placement | Where |
| --- | --- |
| Classic | The workspace's data plane. |
| Serverless | A pool the platform runs and scales, one sandboxed worker per job. DuckDB only. |

Serverless is offered in SaaS (our serverless data plane, isolated per account and per job) and BYOC (an autoscaled pool inside the deployment's data plane). It is never offered to hybrid accounts, because the data would leave the customer's cloud account.

## Policies and quotas

Account admins set compute policies: allowed sizes, the largest `max_workers`, whether serverless is allowed, and whether workspace members may create compute. The account's quotas cap its total concurrent workers. Creating or resizing past a policy is `INVALID_PARAMETER_VALUE`; past a quota it is `RESOURCE_EXHAUSTED`.

## Who can do what

Computes are workspace objects with their own ACL ladder; each level includes the ones before it:

| Level | Can |
| --- | --- |
| `CAN_USE` | Run jobs or queries on it, see it in the list. |
| `CAN_MONITOR` | See its health and query history. |
| `CAN_MANAGE` | Rename, resize, start and stop it; see an attached compute's connection settings; change its ACL. |
| `IS_OWNER` | Delete it and rotate an attached compute's secret. |

Creating a compute needs `WORKSPACE_ADMIN`, or the workspace setting that lets members create it, within the account's policies and enabled engines. The creator becomes `IS_OWNER`. Deleting a compute that runs a job, or that a workflow task names, is refused.

## In the console

**Compute** in the workspace console lists the computes you can use, by kind (job pools, SQL warehouses), engine and state, with running and queued jobs and start or stop per row. A compute's page has:

- **Overview** - its configuration, and settings for `CAN_MANAGE` holders;
- **Connection** - attached computes only, as above;
- **Health** - state, running and queued jobs, the state timeline and agent heartbeats (`CAN_MONITOR`);
- **Permissions** - grant and revoke levels.

Usage is metered per engine in compute-hours; an add-on engine's hours are billed separately from DuckDB's.
