---
title: Stream ingest
description: Read Kafka-protocol topics - Redpanda first-class, Apache Kafka too - into a bronze Iceberg table with a stream_ingest job.
---

:::caution[Preview]
Stream ingest is built and runs on the local stack, but its acceptance test (AC-STREAM-01) is still marked planned in the contracts. Redpanda Iceberg Topics (AC-STREAM-02) are not available yet.
:::

A `stream_ingest` job reads one or more topics from a Kafka-protocol broker and appends them to one bronze table (ADR-031). It works against Redpanda, Apache Kafka and other compatible brokers. The internal job queue is not a broker and stays on Postgres.

The data-plane agent dials the broker; the control plane never connects to one, and the broker password never leaves the data plane.

## Create the connection

A `KAFKA` catalog connection holds the broker settings. Non-secret options go in `options`:

| Option | Values |
| --- | --- |
| `bootstrap_servers` | Comma-separated `host:port` list. |
| `security_protocol` | `PLAINTEXT`, `SASL_PLAINTEXT`, `SSL` or `SASL_SSL`. |
| `sasl_mechanism` | `PLAIN`, `SCRAM-SHA-256` or `SCRAM-SHA-512`. |
| `username` | The SASL user. |
| `flavor` | `redpanda` or `kafka`. |
| `schema_registry_url` | Optional. |

The password is a secret option. It is refused in `options` (`INVALID_PARAMETER_VALUE`); send it to the query gateway with `putConnectionSecrets`, which stores it encrypted in the data plane:

```sh
LAKE=http://127.0.0.1:8480/api
curl -s -X POST "$LAKE/2.1/unity-catalog/connections" -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
  -d '{"name": "redpanda-dev", "connection_type": "KAFKA", "options": {
        "bootstrap_servers": "127.0.0.1:19093", "security_protocol": "SASL_PLAINTEXT",
        "sasl_mechanism": "SCRAM-SHA-256", "username": "lake", "flavor": "redpanda"}}'

curl -s -X PUT "http://127.0.0.1:8485/api/1.0/lake/connections/redpanda-dev/secret-options" \
  -H "Authorization: Bearer $DATA_TOKEN" -H 'Content-Type: application/json' \
  -d '{"options": {"sasl_password": "<password>"}}'
```

Secret values are never returned, logged or audited. Using the connection needs `USE CONNECTION` on it; managing its secrets needs `MANAGE`.

## Submit a job

```sh
curl -s -X POST "$LAKE/1.0/lake/jobs" -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
  -d '{"kind": "stream_ingest", "payload": {
        "connection": "redpanda-dev",
        "topics": ["orders"],
        "target_table": "demo.bronze.orders_raw",
        "format": "json",
        "starting_offsets": "earliest",
        "max_records": 1000000}}'
```

| Payload field | Meaning |
| --- | --- |
| `connection` | The `KAFKA` connection. `USE CONNECTION` is checked at submit. |
| `topics` | 1 to 16 topic names. |
| `target_table` | `catalog.schema.table`. The write is checked as the run-as principal: `MODIFY` on the table, or `CREATE TABLE` and `USE SCHEMA` when the job creates it. |
| `format` | `json` (default) keeps the value as text; `raw` keeps key and value as bytes. |
| `starting_offsets` | `earliest` (default) or `latest`; used only for partitions with no rows in the table yet. |
| `max_records` | Default 1,000,000, at most 10,000,000. |

Schedule it with a [workflow](/guides/data-engineering/workflows/) or the [jobs scheduler](/guides/data-engineering/jobs-and-schedules/). There is no continuous mode yet: each run is one available-now batch.

## The bronze table

Every row carries the message and its position:

| Column | Holds |
| --- | --- |
| `_topic`, `_partition`, `_offset` | Where the record came from. |
| `_timestamp` | The record timestamp. |
| `_key` | The message key. |
| `value` | The message value. |

Decoding the value into columns is a later transform; see [Transform with SQL](/guides/data-engineering/transform-with-sql/).

## Exactly once, with offsets in the table

There are no consumer groups. Each run reads every partition from the offset after the highest `_offset` already in the table, up to the high watermark seen when the run started, and commits the rows in one Iceberg commit. Offsets and data therefore move together:

- a second run with no new records appends nothing;
- a retried run duplicates and skips nothing.

A run reads at most **256 MiB** from the brokers. If a topic holds more, the next run continues where the last stopped. Brokers read are metered as streaming ingest usage.

## Try it locally

`dev/up.sh` starts Redpanda in the compose stack:

| Port | Use |
| --- | --- |
| 19092 | Kafka API, no authentication |
| 19093 | Kafka API with SASL (`SCRAM-SHA-256`) |
| 18081 | Schema registry |
| 19644 | Admin API |

The SASL user and password come from `LAKE_REDPANDA_USER` and `LAKE_REDPANDA_PASSWORD` in `.env` (a local-only default). Create a topic with `rpk` inside the container, for example `docker exec <redpanda container> rpk topic create orders`, produce a few records, then submit the job above.

## Next steps

- [Ingest data](/guides/data-engineering/ingest-data/) - the other ingest paths.
- [Data boundary](/guides/security/data-boundary/) - why the secret stays in the data plane.
