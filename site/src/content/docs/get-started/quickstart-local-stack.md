---
title: Quickstart (local stack)
description: Start the metastore, a data-plane agent, the query gateway and the web console with one command, create an Iceberg table, run a job and query a served mart.
---

This walkthrough runs every built component on your machine: the metastore (with the scheduler and agent stream), one data-plane agent with DuckDB workers, the query gateway and the web console, on top of the development stack (Postgres, OpenFGA, RustFS, ClickHouse, operational Postgres, Redpanda) in Docker. Everything binds to `127.0.0.1`.

One command starts it all. Then you create a catalog, a schema and an Iceberg table with `curl`, read it from your own DuckDB, write to it through a job, copy it into ClickHouse as a mart, and query the mart through the gateway.

:::caution[Development only]
The stack uses static development tokens (`Bearer dev:<name>`), which the metastore accepts only on a loopback address. Nothing here is a deployment.
:::

## Before you begin

- Docker with the compose plugin.
- A Rust toolchain with `cargo`.
- Node.js 20.9 or later, for the web console.
- `curl`, `jq` and `lsof`.
- The DuckDB 2.0 command-line client, for the step that attaches the catalog from outside.
- A clone of the repository; run every command from its root.

The stack takes host ports 5442 (Postgres), 8090 and 8091 (OpenFGA), 9100 and 9101 (RustFS), 8123 (ClickHouse) and 5443 (operational Postgres) in Docker, plus Redpanda on 19092 (Kafka API), 19093 (Kafka API with SASL), 18081 (schema registry) and 19644 (admin API), and 8480 (metastore), 8490 (agent stream), 8485 (query gateway) and 3470 (web console) for the services. In hybrid mode the agent also takes 8492 (its loopback catalog proxy).

## Start the stack

```sh
dev/up.sh
```

On a fresh clone it copies `.env.example` to `.env`, then:

1. starts the Docker services and waits until they are healthy;
2. runs `dev/bootstrap.sh --write` when `.env` lacks the storage or token settings (bucket, IAM users, STS check, `LAKE_*` lines);
3. runs `dev/pki.sh`, which keeps a current dev certificate authority in `dev/pki/` (gitignored);
4. builds `lake-metastore`, `lake-agent` and `lake-query-gateway` (debug) and `lake-worker` (release) into `target/b`;
5. starts the metastore, agent `agent-1`, the query gateway and the web console in the background, each with only the settings it needs, and waits for each to be ready.

It ends with a status table:

```text
COMPONENT    PID       PORT    HEALTHY  NOTE
postgres     docker    5442    yes      container running
openfga      docker    8090    yes      container running
rustfs       docker    9100    yes      container running
clickhouse   docker    8123    yes      container running
oltp         docker    5443    yes      container running
metastore    22194     8480    yes      managed
agent-1      22283     -       yes      managed
gateway      22320     8485    yes      managed
web          22376     3470    yes      managed
```

Logs go to `.local/logs/<component>.log` and pid files to `.local/run/`. Running `dev/up.sh` again reuses what it already started; it refuses to start a component whose port is held by another process. `dev/status.sh` prints the table again.

| Option | Effect |
| --- | --- |
| `--saas` / `--hybrid` | Deployment mode (default: `LAKE_DEPLOYMENT_MODE` in `.env`, else `saas`). In hybrid mode the metastore gets no storage setting and signs grants; the agent holds the storage identities. See [Deployment modes](/guides/admin/deployment-modes/). |
| `--byoc` | Also start a dedicated BYOC deployment of the platform account `byoc-dev` (`LAKE_BYOC_ACCOUNT_NAME`): its own metastore on 8580, agent stream 8590, an `agent-byoc` and a gateway on 8585. The main stack acts as its platform plane. |
| `--no-web` | Do not start the web console. |
| `--no-web-hosts` | Serve every console on `localhost:3470` under its path root (`/platform`, `/account`, `/w/<workspace>`) instead of one host per console. |
| `--no-seed` | Skip `dev/seed-personas.sh`, so the dev personas' Keycloak users are not created. |
| `--no-build` | Skip `cargo build` and use the binaries already in `target/b`. |
| `--restart` | Stop the managed processes first, so they pick up newly built code. |

## Check that jobs run end to end

```sh
dev/smoke.sh
```

As the first admin in `LAKE_METASTORE_ADMINS`, it creates catalog `smoke` and schema `s1`, creates and fills a table with two SQL jobs that `agent-1` runs, serves the table as a mart, and queries the mart through the gateway with a data token:

```text
PASS  metastore answers as admin
PASS  catalog smoke and schema s1 exist
PASS  SQL job creates lake.s1.orders_20261211182721 (job f12e8ed2-... succeeded via agent-1)
PASS  SQL job inserts 3 rows (job 2119180d-... succeeded via agent-1)
PASS  mart smoke_mart_20261211182721 copied into ClickHouse (job 7145a5ff-...)
PASS  data token issued (value not shown)
PASS  gateway query on smoke_mart_20261211182721 returns [[3,25.75]]
```

## Open the web console

Each console has its own host. Browsers resolve `*.localhost` to loopback, so nothing needs configuring; the port stays in the URL:

| Console | Host |
| --- | --- |
| Platform | `http://platform.localhost:3470` |
| Account | `http://<account>.admin.localhost:3470` |
| Workspace | `http://<deployment_name>.localhost:3470` |

Open `http://localhost:3470/sign-in` (or a console host directly), choose **Continue with SSO** and sign in on Keycloak with a persona's email, for example `admin@dev.lake.example`, and the password `LAKE_DEV_PERSONA_PASSWORD` from `.env`; you land on that persona's host. Every console - platform, account and workspace - signs in this way; there is no persona picker. Moving between hosts of one account, for example from the account console to a workspace, hands the session over with a one-time code; sessions are host-only cookies. A workspace's `deployment_name` is returned by the workspace API. With `dev/up.sh --no-web-hosts` everything stays on `localhost:3470` under `/platform`, `/account` and `/w/<workspace>`. See [Accounts and workspaces](/guides/admin/accounts-and-workspaces/#console-hosts).

The console calls the metastore through its own `/api` proxy and the query gateway directly at `http://localhost:8485`.

### Dev personas

`dev/up.sh` runs `dev/seed-personas.sh`, which creates the users, groups, grants, a `demo` catalog with `sales.orders`, the `analytics` workspace with a SQL warehouse `analytics-wh`, and a second tenant `acme` through the public API. It also creates each persona as a Keycloak user (`<persona>@<account>.lake.example`, staff in the `staff` realm) and prints the emails. The list is `web/src/lib/session/dev-personas.json`. Re-run `dev/seed-personas.sh --check` to call each persona's representative endpoints and print PASS or FAIL.

| Persona | Console | Role |
| --- | --- | --- |
| `platform` | Platform | Creates, suspends and reactivates accounts; sees no account data. |
| `admin` | Account | Account and metastore admin; first name in `LAKE_METASTORE_ADMINS`. |
| `ops-admin` | Account | Account admin, not a metastore admin. |
| `outsider` | Account | Account user with no workspace assignment; refused in `analytics`. |
| `acme-admin` | Account | First admin of the second tenant `acme`. |
| `ws-admin` | Workspace | Workspace admin of `analytics`; no data access. |
| `data-engineer` | Workspace | Creates tables, workflows and computes; reads and writes `demo`. |
| `analyst` | Workspace | Runs SQL on `analytics-wh` and reads `demo.sales`. |
| `viewer` | Workspace | Browses `demo` metadata; every table read is refused. |
| `ai-dev` | Workspace | Registers models and functions in `demo.ml`; creates serving endpoints. |
| `sp-etl` | Workspace | Service principal for ETL jobs; OAuth client credentials only, its secret is in `.local/dev-personas/` (mode 600). |

### Use it from another machine

The services listen on loopback only. Forward the console, Keycloak (sign-in) and Mailpit (invitation mail), the query gateway, the AI gateway and (if you read the docs there) the docs site, and keep using `localhost` names, not `127.0.0.1` - the per-console hosts and the gateways' CORS allowlist depend on them:

```sh
ssh -L 3470:127.0.0.1:3470 -L 8470:127.0.0.1:8470 -L 8471:127.0.0.1:8471 -L 8485:127.0.0.1:8485 -L 8487:127.0.0.1:8487 -L 4321:127.0.0.1:4321 <dev-host>
```

Then open `http://localhost:3470/sign-in` on your own machine; `platform.localhost:3470` and the other hosts resolve to the tunnel. "Continue with SSO" sends the browser to Keycloak at `http://localhost:8470` (the issuer the metastore trusts), so that port must be forwarded too.

## Stop the stack

```sh
dev/down.sh          # stop the web console, gateway, agent and metastore
dev/down.sh --all    # also stop the Docker services
```

`dev/down.sh` stops only processes that `dev/up.sh` started, with their children (DuckDB workers, the Next.js dev server). Docker volumes are kept, so your catalogs and tables survive a restart; `docker compose -f dev/compose.yaml --env-file .env down -v` would delete them.

## Walkthrough

The rest of this page works against the running stack. `admin` is a metastore admin (from `LAKE_METASTORE_ADMINS`).

### 1. Create a catalog and a schema

`admin` creates the catalog, so it owns it.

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

### 2. Create an Iceberg table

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

### 3. Attach the catalog from DuckDB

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

### 4. Submit a SQL job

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

The submit call returns `202` with the job `pending`; repeat the second command until `status` is `succeeded`. `agent-1` claims and runs it. Then, in DuckDB:

```sql
SELECT * FROM lake.sales.orders ORDER BY id;
```

### 5. Serve the table as a mart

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

### 6. Query the mart through the gateway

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

### 7. Optional: try a row filter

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

Two side effects follow from the credential rule (AC-CRED-02, AC-POL-03). Your DuckDB session from step 3 is an external engine, so it no longer gets credentials for `orders`, even as `alice`. Jobs and mart refreshes running as `alice` still work, because both policies are inert for her: they compile to `TRUE` and to the bare column. Remove the policies to restore the earlier behaviour:

```sh
curl -s -X DELETE "$LAKE/1.0/lake/tables/demo.sales.orders/row-filter" -H 'Authorization: Bearer dev:alice' > /dev/null
curl -s -X DELETE "$LAKE/1.0/lake/tables/demo.sales.orders/column-masks/item" -H 'Authorization: Bearer dev:alice' | jq
```

## Troubleshooting

| Message | Cause |
| --- | --- |
| `port 8480 is taken by pid ...` (`dev/up.sh`) | Another process, not started by `dev/up.sh`, holds the port. Stop it, or change the port in `.env`. |
| `<component> exited during start` (`dev/up.sh`) | The last log lines follow; the full log is in `.local/logs/`. |
| `the running metastore is saas, not hybrid` | Switch modes with `dev/up.sh --restart --hybrid` (or `--saas`). |
| `LAKE_DEV_AUTH=1 is only allowed with a loopback LAKE_LISTEN` | `LAKE_LISTEN` is not a `127.0.0.1` address. |
| `agent stream server disabled (LAKE_AGENT_SERVER_TLS_* not set)` | Manual start: `.local/pki.env` was not sourced before starting the metastore; agents cannot connect. |
| `the agent server needs LAKE_TOKEN_KEY` | Re-run `dev/bootstrap.sh --write`, which adds the token keys. |
| `LAKE_CLICKHOUSE_PASSWORD is not set` (agent) | Manual start: `.env` was not sourced in the agent's terminal. |
| Job stays `pending` | No agent is connected; `dev/status.sh` shows whether `agent-1` is, and `.local/logs/agent-1.log` why not. |

## Next steps

- [Connect DuckDB](/develop/connect-duckdb/) - attach options, the platform worker and what external access requires.
- [Jobs and schedules](/guides/data-engineering/jobs-and-schedules/) - the job lifecycle, leases and retries.
- [Tutorials](/get-started/tutorials/) - isolate a catalog to a workspace and grant through a group.
- [Row filters and column masks](/guides/governance/privileges-and-ownership/#row-filters-and-column-masks) - the expression language and the credential rule.

## Appendix: start the services by hand

`dev/up.sh` automates these steps. Run them yourself to see each piece, or to start a service under a debugger. Stop the managed processes first (`dev/down.sh`); the ports are the same.

### 1. Start the development stack

```sh
cp .env.example .env
docker compose -f dev/compose.yaml --env-file .env up -d
```

`.env.example` holds placeholder passwords for local use only.

### 2. Bootstrap storage and configuration

```sh
dev/bootstrap.sh --write
```

This creates the `lake` bucket in RustFS, a bucket-scoped policy, the IAM users `lake-metastore` and `lake-sts`, proves that STS AssumeRole with a prefix session policy works, and merges the `LAKE_*` settings into `.env`: database and OpenFGA URLs, storage and STS identities, `LAKE_DEV_AUTH=1`, `LAKE_METASTORE_ADMINS=admin`, token keys, ClickHouse, agent stream and gateway addresses. It is safe to run again.

### 3. Create the development certificate authority

The agent and the metastore authenticate each other with mutual TLS (P-AGENT-01). Generate a dev CA, a server certificate and one agent certificate, and keep the printed settings in a file:

```sh
mkdir -p .local
dev/pki.sh --agents 1 > .local/pki.env
```

The certificates go to `dev/pki/` (gitignored). `.local/pki.env` holds `LAKE_AGENT_SERVER_TLS_*` for the metastore and `LAKE_AGENT_TLS_*` for agent `agent-1`.

### 4. Build the services

```sh
cargo build --release -p lake-metastore -p lake-agent -p lake-worker -p lake-query-gateway
```

Build the worker in release mode: it embeds DuckDB, whose downloaded extensions are release builds. The agent starts `lake-worker` from the directory it runs from, so keep the two together in `target/release/`.

### 5. Start the metastore

In a new terminal at the repository root:

```sh
set -a; . ./.env; . ./.local/pki.env; set +a
target/release/lake-metastore
```

On start it applies database migrations, creates the OpenFGA store `noddle-lake`, ensures the account's metastore and its `default` workspace, and logs `metastore ready` on `127.0.0.1:8480` and `agent stream server ready` on `127.0.0.1:8490`.

### 6. Start a data-plane agent

In another terminal:

```sh
set -a; . ./.env; . ./.local/pki.env; set +a
target/release/lake-agent
```

The agent dials out to `https://localhost:8490` with its client certificate (its id, `agent-1`, is the certificate's CN) and waits for job offers. It never listens on a port.

### 7. Start the query gateway

In another terminal:

```sh
set -a; . ./.env; set +a
target/release/lake-query-gateway
```

It listens on `127.0.0.1:8485` and finds the OpenFGA store the metastore created, so start it after the metastore.

### 8. Start the web console

```sh
cd web && npm install
NEXT_PUBLIC_LAKE_GATEWAY_URL=http://localhost:8485 LAKE_METASTORE_URL=http://127.0.0.1:8480 \
  npm run dev -- --hostname 127.0.0.1
```

Stop each service with Ctrl+C, and the Docker services with `docker compose -f dev/compose.yaml --env-file .env stop`.
