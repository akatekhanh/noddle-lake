---
title: Quickstart (local stack)
description: Run the metastore, a data-plane agent and the query gateway locally, create an Iceberg table, run a job and query a served mart.
---

This walkthrough runs every built component on your machine: the metastore (with the scheduler and agent stream), one data-plane agent with DuckDB workers, and the query gateway, on top of the development stack (Postgres, OpenFGA, RustFS, ClickHouse) in Docker. Everything binds to `127.0.0.1`.

You will create a catalog, a schema and an Iceberg table with `curl`, read it from your own DuckDB, write to it through a job, copy it into ClickHouse as a mart, and query the mart through the gateway.

:::caution[Development only]
The stack uses static development tokens (`Bearer dev:<name>`), which the metastore accepts only on a loopback address. Nothing here is a deployment.
:::

## Before you begin

- Docker with the compose plugin.
- A Rust toolchain with `cargo`.
- `curl` and `jq`.
- The DuckDB 2.0 command-line client, for the step that attaches the catalog from outside.
- A clone of the repository; run every command from its root.

The dev stack takes host ports 5442 (Postgres), 8090 and 8091 (OpenFGA), 9100 and 9101 (RustFS), 8123 (ClickHouse) and 5443 (operational Postgres). The services you start take 8480 (metastore), 8490 (agent stream) and 8485 (query gateway).

## 1. Start the development stack

```sh
cp .env.example .env
docker compose -f dev/compose.yaml --env-file .env up -d
```

`.env.example` holds placeholder passwords for local use only.

## 2. Bootstrap storage and configuration

```sh
dev/bootstrap.sh --write
```

This creates the `lake` bucket in RustFS, a bucket-scoped policy, the IAM users `lake-metastore` and `lake-sts`, proves that STS AssumeRole with a prefix session policy works, and merges the `LAKE_*` settings into `.env`: database and OpenFGA URLs, storage and STS identities, `LAKE_DEV_AUTH=1`, `LAKE_METASTORE_ADMINS=admin`, token keys, ClickHouse, agent stream and gateway addresses. It is safe to run again.

## 3. Create the development certificate authority

The agent and the metastore authenticate each other with mutual TLS (P-AGENT-01). Generate a dev CA, a server certificate and one agent certificate, and keep the printed settings in a file:

```sh
mkdir -p .local
dev/pki.sh --agents 1 > .local/pki.env
```

The certificates go to `dev/pki/` (gitignored). `.local/pki.env` holds `LAKE_AGENT_SERVER_TLS_*` for the metastore and `LAKE_AGENT_TLS_*` for agent `agent-1`.

## 4. Build the services

```sh
cargo build --release -p lake-metastore -p lake-agent -p lake-worker -p lake-query-gateway
```

Build the worker in release mode: it embeds DuckDB, whose downloaded extensions are release builds. The agent starts `lake-worker` from the directory it runs from, so keep the two together in `target/release/`.

## 5. Start the metastore

In a new terminal at the repository root:

```sh
set -a; . ./.env; . ./.local/pki.env; set +a
target/release/lake-metastore
```

On start it applies database migrations, creates the OpenFGA store `noddle-lake`, ensures the account's metastore and its `default` workspace, and logs `metastore ready` on `127.0.0.1:8480` and `agent stream server ready` on `127.0.0.1:8490`.

## 6. Create a catalog and a schema

Back in your first terminal. `admin` is a metastore admin (from `LAKE_METASTORE_ADMINS`); it creates the catalog, so it owns it.

```sh
LAKE=http://127.0.0.1:8480/api

curl -s -X POST "$LAKE/2.1/unity-catalog/catalogs" \
  -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
  -d '{"name": "demo"}' | jq '{name, owner, isolation_mode}'

curl -s -X POST "$LAKE/2.1/unity-catalog/schemas" \
  -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
  -d '{"name": "sales", "catalog_name": "demo"}' | jq '{full_name, owner}'
```

Grant `alice` what she needs to create, read and write tables in the catalog. `EXTERNAL USE SCHEMA` lets her own DuckDB (an external engine) receive storage credentials; only the catalog owner can grant it.

```sh
curl -s -X PATCH "$LAKE/2.1/unity-catalog/permissions/catalog/demo" \
  -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
  -d '{"changes": [{"principal": "alice", "add": ["USE CATALOG", "USE SCHEMA", "CREATE TABLE", "SELECT", "MODIFY", "EXTERNAL USE SCHEMA"]}]}' | jq
```

## 7. Create an Iceberg table

Tables are created through the Iceberg REST catalog that the metastore serves under `/api/2.1/unity-catalog/iceberg`:

```sh
curl -s -X POST "$LAKE/2.1/unity-catalog/iceberg/v1/catalogs/demo/namespaces/sales/tables" \
  -H 'Authorization: Bearer dev:alice' -H 'Content-Type: application/json' \
  --data @- <<'JSON' | jq '."metadata-location"'
{
  "name": "orders",
  "schema": {
    "type": "struct",
    "schema-id": 0,
    "fields": [
      {"id": 1, "name": "id", "required": false, "type": "long"},
      {"id": 2, "name": "item", "required": false, "type": "string"},
      {"id": 3, "name": "amount", "required": false, "type": "double"}
    ]
  },
  "properties": {"format-version": "2"}
}
JSON
```

The same table through the Unity Catalog API:

```sh
curl -s "$LAKE/2.1/unity-catalog/tables/demo.sales.orders" \
  -H 'Authorization: Bearer dev:alice' | jq '{table_type, data_source_format, owner, columns: [.columns[].name]}'
```

## 8. Attach the catalog from DuckDB

Start `duckdb` and attach the catalog as `alice`. DuckDB gets the storage endpoint and short-lived credentials for this table only from the catalog's `loadTable` response; you configure no S3 secret.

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
SELECT count(*) FROM lake.sales.orders;
```

The table is empty for now. Keep the DuckDB session open.

## 9. Start a data-plane agent

In a third terminal:

```sh
set -a; . ./.env; . ./.local/pki.env; set +a
target/release/lake-agent
```

The agent dials out to `https://localhost:8490` with its client certificate (its id, `agent-1`, is the certificate's CN) and waits for job offers. It never listens on a port.

## 10. Submit a SQL job

A `sql` job runs its statements in a DuckDB worker as the job's run-as principal (the caller). Inside the job the catalog is attached as `lake`.

```sh
JOB=$(curl -s -X POST "$LAKE/1.0/lake/jobs" \
  -H 'Authorization: Bearer dev:alice' -H 'Content-Type: application/json' \
  --data @- <<'JSON' | jq -r .id
{
  "kind": "sql",
  "max_attempts": 3,
  "payload": {
    "catalog": "demo",
    "sql": "INSERT INTO lake.sales.orders VALUES (1, 'widget', 9.5), (2, 'gadget', 12.0), (3, 'gizmo', 4.25)"
  }
}
JSON
)

curl -s "$LAKE/1.0/lake/jobs/$JOB" -H 'Authorization: Bearer dev:alice' \
  | jq '{status, attempt, run_as, claimed_by, error}'
```

The submit call returns `202` with the job `pending`; repeat the second command until `status` is `succeeded`. Then, in DuckDB:

```sql
SELECT * FROM lake.sales.orders ORDER BY id;
```

## 11. Start the query gateway

In a fourth terminal:

```sh
set -a; . ./.env; set +a
target/release/lake-query-gateway
```

It listens on `127.0.0.1:8485` and finds the OpenFGA store the metastore created, so start it after the metastore.

## 12. Serve the table as a mart

Creating a mart records it and queues a `serve_copy` job pinned to the table's current snapshot. Alice owns the table, so she holds the `MANAGE` it needs.

```sh
MART=$(curl -s -X POST "$LAKE/1.0/lake/serving/marts" \
  -H 'Authorization: Bearer dev:alice' -H 'Content-Type: application/json' \
  -d '{"name": "orders_mart", "source_table": "demo.sales.orders"}')
echo "$MART" | jq '{id, target_database, target_table, snapshot_id, last_job_id}'

curl -s "$LAKE/1.0/lake/jobs/$(echo "$MART" | jq -r .last_job_id)" \
  -H 'Authorization: Bearer dev:alice' | jq '{kind, status}'
```

Wait for the copy job to reach `succeeded`.

## 13. Query the mart through the gateway

The browser path: get a short-lived data token from the metastore, then call the gateway directly with it.

```sh
TOKEN=$(curl -s -X POST "$LAKE/1.0/lake/data-tokens" \
  -H 'Authorization: Bearer dev:alice' -H 'Content-Type: application/json' -d '{}' | jq -r .token)

curl -s -X POST http://127.0.0.1:8485/api/1.0/lake/query \
  -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"sql": "SELECT id, item, amount FROM orders_mart ORDER BY id"}' | jq
```

The response carries `columns`, `rows`, `row_count` and `truncated`. Now try it as someone with no grants:

```sh
BOB=$(curl -s -X POST "$LAKE/1.0/lake/data-tokens" \
  -H 'Authorization: Bearer dev:bob' -H 'Content-Type: application/json' -d '{}' | jq -r .token)

curl -s -X POST http://127.0.0.1:8485/api/1.0/lake/query \
  -H "Authorization: Bearer $BOB" -H 'Content-Type: application/json' \
  -d '{"sql": "SELECT id FROM orders_mart"}' | jq
```

`bob` gets `PERMISSION_DENIED`: a mart is readable only by principals who may `SELECT` its source table.

## 14. Optional: try a row filter

A row filter and a column mask change what each caller sees of the same mart (phase 3). Give `bob` read access to the catalog, as its owner `admin`:

```sh
curl -s -X PATCH "$LAKE/2.1/unity-catalog/permissions/catalog/demo" \
  -H 'Authorization: Bearer dev:admin' -H 'Content-Type: application/json' \
  -d '{"changes": [{"principal": "bob", "add": ["USE CATALOG", "USE SCHEMA", "SELECT"]}]}' | jq
```

As `alice`, who owns `orders` and so holds `MANAGE` on it, set a filter that shows `bob` only orders under 10 and a mask that hides `item` from everyone but her:

```sh
curl -s -X PUT "$LAKE/1.0/lake/tables/demo.sales.orders/row-filter" \
  -H 'Authorization: Bearer dev:alice' -H 'Content-Type: application/json' \
  --data @- <<'JSON' | jq .row_filter.expression
{"expression": "current_user() = 'alice' OR amount < 10"}
JSON

curl -s -X PUT "$LAKE/1.0/lake/tables/demo.sales.orders/column-masks/item" \
  -H 'Authorization: Bearer dev:alice' -H 'Content-Type: application/json' \
  --data @- <<'JSON' | jq '.column_masks[].expression'
{"expression": "CASE WHEN current_user() = 'alice' THEN item ELSE '***' END"}
JSON
```

Query the mart as each of them. Data tokens live 15 minutes, so fetch fresh ones:

```sh
for who in alice bob; do
  T=$(curl -s -X POST "$LAKE/1.0/lake/data-tokens" \
    -H "Authorization: Bearer dev:$who" -H 'Content-Type: application/json' -d '{}' | jq -r .token)
  echo "$who:"
  curl -s -X POST http://127.0.0.1:8485/api/1.0/lake/query \
    -H "Authorization: Bearer $T" -H 'Content-Type: application/json' \
    -d '{"sql": "SELECT id, item, amount FROM orders_mart ORDER BY id"}' | jq -c .rows
done
```

`alice` sees all three orders. `bob` sees orders 1 and 3 with `item` as `***`; order 2 (12.0) is filtered out before his query runs. The gateway asks the metastore for the policies on every query, so the change applied at once without touching the mart.

Two side effects follow from the credential rule (AC-CRED-02, AC-POL-03). Your DuckDB session from step 8 is an external engine, so it no longer gets credentials for `orders`, even as `alice`. Jobs and mart refreshes running as `alice` still work, because both policies are inert for her: they compile to `TRUE` and to the bare column. Remove the policies to restore the earlier behaviour:

```sh
curl -s -X DELETE "$LAKE/1.0/lake/tables/demo.sales.orders/row-filter" -H 'Authorization: Bearer dev:alice' > /dev/null
curl -s -X DELETE "$LAKE/1.0/lake/tables/demo.sales.orders/column-masks/item" -H 'Authorization: Bearer dev:alice' | jq
```

## Stop the stack

Stop the three services with Ctrl+C, then:

```sh
docker compose -f dev/compose.yaml --env-file .env down
```

This keeps the Docker volumes, so your catalog and tables survive a restart. `down -v` would delete them.

## Troubleshooting

| Message | Cause |
| --- | --- |
| `LAKE_DEV_AUTH=1 is only allowed with a loopback LAKE_LISTEN` | `LAKE_LISTEN` is not a `127.0.0.1` address. |
| `agent stream server disabled (LAKE_AGENT_SERVER_TLS_* not set)` | `.local/pki.env` was not sourced before starting the metastore; agents cannot connect. |
| `the agent server needs LAKE_TOKEN_KEY` | Re-run `dev/bootstrap.sh --write`, which adds the token keys. |
| `LAKE_CLICKHOUSE_PASSWORD is not set` (agent) | `.env` was not sourced in the agent's terminal. |
| Job stays `pending` | No agent is connected; check the agent's log for the stream connection. |

## Next steps

- [Connect DuckDB](/develop/connect-duckdb/) - attach options, the platform worker and what external access requires.
- [Jobs and schedules](/guides/data-engineering/jobs-and-schedules/) - the job lifecycle, leases and retries.
- [Tutorials](/get-started/tutorials/) - isolate a catalog to a workspace and grant through a group.
- [Row filters and column masks](/guides/governance/privileges-and-ownership/#row-filters-and-column-masks) - the expression language and the credential rule.
