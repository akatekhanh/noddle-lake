---
title: Synced tables
description: Copy lake tables into operational Postgres at a pinned snapshot, and feed Postgres inserts, updates and deletes back into the lake exactly once in effect.
---

Lake tables and [operational Postgres](/guides/oltp/operational-postgres/) tables are kept in step in both directions (ADR-014):

- a **synced table** copies a lake table into a Postgres table of a database instance (lake to Postgres);
- a **change feed** applies the inserts, updates and deletes of a Postgres table to a lake table (Postgres to lake).

Both run as data-plane agent jobs - kinds `sync_table` and `change_feed` - so they follow the same claim, lease and retry rules as every other job. The agent reaches Postgres only through its `OltpProvider` over the wire protocol, and reads and writes the lake only through a DuckDB worker acting as the job's run-as principal. These features are ours, built on any Postgres; they do not depend on a managed service.

The examples use an instance named `shop` (see [Database instances](/guides/oltp/operational-postgres/#database-instances)) and `LAKE=http://127.0.0.1:8480/api`. Every operation is in the [REST API reference](/reference/generated/rest-api/#oltp).

## Synced tables

### Create one

```sh
SYNCED=$(curl -s -X POST "$LAKE/1.0/lake/synced-tables" \
  -H 'Authorization: Bearer dev:alice' -H 'Content-Type: application/json' \
  -d '{"database_instance": "shop", "source_table": "demo.sales.orders",
       "target_table": "app.orders", "mode": "TRIGGERED"}')
echo "$SYNCED" | jq '{id, mode, snapshot_id, last_job_id}'
```

- `source_table` is an Iceberg table with at least one snapshot; one without is `INVALID_PARAMETER_VALUE`.
- `target_table` is a Postgres `schema.table` in lowercase; a bare name means `public`. It is unique in the instance.
- `mode` is `SNAPSHOT` (the default) or `TRIGGERED`.

The call returns `202` with the synced table pinned to the source's current snapshot (`snapshot_id`) and a queued `sync_table` job (`last_job_id`). The job runs as the caller, recorded as `created_by`.

### What the copy does

The worker exports the source at exactly the pinned snapshot; the agent loads it into a staging table and, in one Postgres transaction, drops the old target, renames the staging table into place and sets the table's comment to `{"source_table_id": ..., "snapshot_id": ...}`. Readers see the old copy or the new one, never a mix. When the job succeeds, `synced_snapshot_id` and `synced_at` are set.

The Postgres table equals the lake table at that snapshot, and a later lake commit does not reach it (AC-OLTP-01). Column types map from DuckDB to Postgres: `BOOLEAN`, integer types, `FLOAT`/`DOUBLE`, `DECIMAL(p,s)`, `VARCHAR`, `UUID`, `DATE`, `TIME`, `TIMESTAMP` and `TIMESTAMP WITH TIME ZONE`. A column of any other type fails the job.

### Refresh

In `TRIGGERED` mode a refresh moves the copy to the source's current snapshot:

```sh
curl -s -X POST "$LAKE/1.0/lake/synced-tables/$(echo "$SYNCED" | jq -r .id)/refresh" \
  -H 'Authorization: Bearer dev:alice' | jq '{snapshot_id, last_job_id}'
```

The response carries the new `snapshot_id` and `last_job_id`. Refreshing a `SNAPSHOT` synced table is `INVALID_PARAMETER_VALUE`: it keeps the copy it was created with.

### Who may create one

A synced table makes its rows readable by everyone who can use the instance, so it is treated like a grant: creating one needs `MANAGE` on the source table **and** `CAN_MANAGE` on the instance (AC-OLTP-03). `SELECT` on the source is not enough.

A source with a row filter or column mask cannot be synced: Postgres would hold the unfiltered rows. Creating the synced table is `PERMISSION_DENIED`, and so is a refresh job when a policy was added after creation. A refresh job also fails with `PERMISSION_DENIED` when its creator no longer holds `MANAGE` on the source when an agent claims it. Refreshing and deleting need `CAN_MANAGE` on the instance; reading needs `CAN_USE`.

Deleting a synced table forgets it; its Postgres table stays until the instance is dropped.

## Change feeds

A change feed applies every committed transaction on a Postgres table to a lake table. The source needs a primary key; the target is an existing lake table with the source's columns.

### Create one

Create the lake table (for example with a [SQL job](/guides/data-engineering/transform-with-sql/)) and the Postgres table, then the feed:

```sql
-- in the lake, as a SQL job's statement
CREATE TABLE lake.sales.customers_fed (id INTEGER, v VARCHAR)
```

```sql
-- in the instance's Postgres database
CREATE TABLE public.src (id integer PRIMARY KEY, v text);
```

```sh
FEED=$(curl -s -X POST "$LAKE/1.0/lake/change-feeds" \
  -H 'Authorization: Bearer dev:alice' -H 'Content-Type: application/json' \
  -d '{"database_instance": "shop", "source_table": "src",
       "target_table": "demo.sales.customers_fed"}')
echo "$FEED" | jq '{id, slot_name, last_job_id}'
```

Creating a feed needs `CAN_MANAGE` on the instance and `MODIFY` on the target table, and every run acts as the creator. There is one feed per lake table and one per source table.

The first `change_feed` job creates the feed's publication and logical replication slot (`slot_name`). Changes committed from then on are fed; rows already in the source table are not copied.

### Run it

Each refresh queues a `change_feed` job that applies every change committed since the last applied position:

```sh
JOB=$(curl -s -X POST "$LAKE/1.0/lake/change-feeds/$(echo "$FEED" | jq -r .id)/refresh" \
  -H 'Authorization: Bearer dev:alice' | jq -r .last_job_id)

curl -s "$LAKE/1.0/lake/jobs/$JOB" -H 'Authorization: Bearer dev:alice' \
  | jq '{status, attempt, result}'
```

After four source transactions - an insert of three rows, an update, a delete, and a transaction that inserts and updates one row - the job reports `"applied_transactions": 4` and the lake table holds the final state of every key. Each run reads up to 10,000 change messages, always whole transactions; refresh again if more are waiting. There is no schedule yet: trigger refreshes from your own scheduler.

### Exactly once in effect

The feed uses core Postgres logical decoding (the built-in `pgoutput` plugin, no extensions). A run:

1. ensures the publication and the slot;
2. reads the last applied LSN from the lake table's property `noddle.change-feed.lsn`;
3. peeks - does not consume - whole transactions from the slot;
4. skips transactions that end at or before that LSN and keeps each key's last state;
5. commits one lake change: a `MERGE` of the changes and the new LSN property, in the same Iceberg commit;
6. only then advances the slot.

The authoritative position is the table property, committed atomically with the data. If an agent dies between steps 5 and 6, the slot is behind the lake; the job's lease expires, another agent claims it, peeks the same transactions, skips them and only advances the slot. That replay reports `"applied_transactions": 0, "skipped_transactions": 1` and leaves the same table (AC-OLTP-02). The feed's `applied_lsn` field shows the last position a run reported; read the committed one from the lake:

```sql
SELECT value FROM iceberg_table_properties('lake.sales.customers_fed')
WHERE key = 'noddle.change-feed.lsn';
```

Deleting a feed forgets it; its slot and publication are dropped with the instance.

## Phase-3 limits

- Synced tables run in `SNAPSHOT` and `TRIGGERED` modes only; continuous mode comes later.
- The API hands out no Postgres credentials; per-principal Postgres roles derived from grants come later.
- A change feed does not backfill rows that existed before its first run.
- Deleting a synced table or change feed keeps its Postgres table, slot and publication until the instance is dropped.
- There is no endpoint yet to grant `CAN_USE` or `CAN_MANAGE` on an instance; its owner is the only holder.
- One development Postgres server stands in for CloudNativePG until packaging (ADR-017) is decided.

## In the console

Open a database instance in the **Databases** area. The **Synced tables** tab creates, refreshes and deletes synced tables; the **Change feeds** tab does the same for change feeds and shows each feed's last applied LSN. A feed with no applied LSN yet is shown as backfilling. See [Databases in the tour](/get-started/tour-of-the-web-console/#databases).

## Next steps

- [Operational Postgres](/guides/oltp/operational-postgres/) - database instances and their ACLs.
- [Privileges and ownership](/guides/governance/privileges-and-ownership/#row-filters-and-column-masks) - why a source with a policy cannot be synced.
- [Jobs and schedules](/guides/data-engineering/jobs-and-schedules/) - the lifecycle sync jobs follow.
