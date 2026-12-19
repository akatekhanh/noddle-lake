---
title: Online feature serving
description: Publish feature tables to the operational Postgres as online tables, define feature specs with lookups and on-demand functions, and serve them from a serving endpoint with low-latency lookups.
---

**Online feature serving** answers "give me the features for these keys" at request time. Three pieces work together:

1. An **online table** - a copy of a [feature table](/guides/ai/feature-tables/) in a database instance of the workspace, kept as a read-only [synced table](/guides/oltp/synced-tables/).
2. A **feature spec** - a catalog object listing which features to look up by which request fields, plus on-demand SQL functions computed from request fields.
3. A **serving endpoint** whose served entity is the feature spec. Clients post records; the AI gateway looks the features up in the online tables and returns them.

## Publish an online table

In **Feature tables**, the **Online** column of a feature table publishes it (pick a database instance), shows its state and copy time, and offers **Refresh now** and **Unpublish**. Or call:

```sh
curl -s -X POST http://localhost:8480/api/1.0/lake/online-tables \
  -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"feature_table": "main.ml.customer_features", "database_instance": "features-db", "mode": "TRIGGERED"}'
```

- Needs `MANAGE` on the feature table and `CAN_MANAGE` on the database instance. The table must have primary keys and no row filter or column mask - synced tables' rules apply.
- One online table per feature table and workspace (`ALREADY_EXISTS` otherwise). The Postgres table defaults to `online.<schema>__<table>`.
- `TRIGGERED` (the default) moves to the newest snapshot when you refresh; `SNAPSHOT` stays pinned to the copied snapshot.
- State: `PROVISIONING` until the first copy lands, then `ONLINE`; `SYNCING` while a newer copy is queued. `behind_source` is true when the served copy is older than the feature table's current snapshot.
- Refresh and remove it with the synced table operations (`POST /api/1.0/lake/synced-tables/{id}/refresh`, `DELETE .../synced-tables/{id}`) on its `synced_table`. `GET /api/1.0/lake/online-tables` lists the ones whose feature table you may `SELECT`.

Continuous sync is not available yet; refresh after the feature table changes, or from a workflow.

## Define a feature spec

**Feature specs** (under **Feature tables**) lists specs and has **Create feature spec**. A spec holds:

- **Lookups** (up to 20) - a feature table, the request fields matched to its primary keys in order (`lookup_key`), the features (columns) to return and optional renames.
- **On-demand functions** (up to 20) - catalog SQL functions whose parameters are bound to request fields or to earlier outputs, each producing one named output.

```sh
curl -s -X POST http://localhost:8480/api/1.0/lake/feature-specs \
  -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"full_name": "main.ml.checkout_features",
       "lookups": [{"table": "main.ml.customer_features",
                    "lookup_key": ["customer_id"],
                    "features": ["spend_30d", "orders_30d"],
                    "rename": {"spend_30d": "spend"}}],
       "functions": [{"function": "main.ml.ticket_ratio",
                      "bindings": {"spend": "spend", "basket": "basket_total"},
                      "output_name": "basket_vs_spend"}]}'
```

Outputs come back in order: the lookup features (renamed), then the on-demand outputs.

- Creating a spec needs `CREATE FUNCTION` on the schema, `SELECT` on each lookup table and `EXECUTE` on each function, checked as you; you own it.
- A feature spec is a **function securable**: it is listed with the schema's functions, granted with `EXECUTE`, and renamed, transferred and dropped with the function operations. Reading it needs `READ METADATA`. It is never callable from SQL or from an MCP functions server.
- A lookup on a table that is not a feature table, a key count that differs from the primary keys, an unknown feature, an unbound function parameter or a duplicate output name is `INVALID_PARAMETER_VALUE`.
- On-demand functions run in an engine with no catalog and no file access: a body that reads a table fails.

## Serve it

Create a [serving endpoint](/guides/ai/serving-endpoints/) with a served entity of `entity_type: "feature_spec"` whose `entity_name` is the spec. Saving needs `EXECUTE` on the spec, checked as the endpoint's creator. Callers need only `CAN_QUERY` on the endpoint.

```sh
curl -s -X POST http://localhost:8487/api/1.0/ai/serving-endpoints/checkout-features/invocations \
  -H "Authorization: Bearer $DATA_TOKEN" -H 'Content-Type: application/json' \
  -d '{"dataframe_records": [{"customer_id": "c-1001", "basket_total": 84.5},
                            {"customer_id": "c-9999", "basket_total": 12.0}]}'
```

The answer is `{"outputs": [{...}, {...}]}`, one object per record, in record order (at most 1,000 records per call).

- A key that is not in the online table gives `null` features.
- A record without a lookup key or a bound field is `INVALID_PARAMETER_VALUE`; a lookup whose table has no online copy is `FAILED_PRECONDITION`.
- Each call runs with the **endpoint creator's** rights - `EXECUTE` on the spec and its functions and `SELECT` on each lookup table, re-checked by the control plane per call - like a served model. A missing one is `PERMISSION_DENIED` naming it.
- The endpoint's rate limits, guardrails, usage counts (no tokens), inference table and traces apply as for any call.

## Where data lives

The control plane keeps the spec's names and definitions and usage counts. The AI gateway reads the online tables in the operational Postgres of its own data plane with the database's read-only role, keys bound as parameters, and computes on-demand functions in process. Request fields, keys and feature values never reach the control plane; in hybrid and BYOC they stay in your account.

## Next steps

- [Feature tables](/guides/ai/feature-tables/) - create the tables you publish.
- [Synced tables](/guides/oltp/synced-tables/) - how the online copy is kept.
- [AI gateway](/guides/ai/ai-gateway/) - limits and inference tables for feature calls.
