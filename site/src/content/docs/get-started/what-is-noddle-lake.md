---
title: What is Noddle Lake
description: A unified data and governance platform built on open formats, with one catalog over every asset and isolation per workspace.
---

Noddle Lake is a data and governance platform: land data in a lakehouse, transform it, govern every asset in one catalog, and serve dashboards and operational apps, with each workspace isolated from the others. It is open source under Apache-2.0 and written in Rust.

## What it is built on

- **Iceberg tables on S3-compatible storage.** Managed tables are Iceberg (ADR-013), stored on RustFS when self-hosted or on S3 (ADR-008).
- **A Unity Catalog-compatible metastore.** It speaks the open-source Unity Catalog REST API and the Iceberg REST catalog protocol, so DuckDB and other engines connect without plugins (ADR-003). Our own extensions live under `/api/1.0/lake`.
- **OpenFGA for every authorization decision.** Grants, ownership and workspace bindings become relationship tuples; every API call is one or more OpenFGA checks (ADR-005).
- **Single-node DuckDB for compute.** Each job runs in its own DuckDB instance in the data plane, reading and writing through the catalog with short-lived, prefix-scoped storage credentials (ADR-006).
- **ClickHouse for serving.** Gold tables are copied into ClickHouse at a pinned snapshot and queried through a gateway that checks privileges first (ADR-007).

## Three planes

The **platform control plane** is ours: it manages tenant accounts as records. Each account's **control plane** holds the consoles, the API, scheduling, identities and the governance services - the metastore, OpenFGA and the policy layer. The **data plane** holds everything that touches data: the agent that claims jobs, DuckDB workers, the query gateway, ClickHouse, operational Postgres and object storage. The data plane only ever dials out, so it can run in a customer's own cloud account. See [Concepts](/get-started/concepts/).

## Where it stands

Phases 1 to 4 are built. Phases 1 and 2 brought the metastore, the DuckDB worker, the data-plane agent, workspaces and catalog bindings, SCIM groups, marts served from ClickHouse and the query gateway, with end-to-end tests. Phase 3 added row filters and column masks, operational Postgres with synced tables and change feeds, and a hybrid mode in which the control plane holds no storage credential. Phase 4 added an append-only audit log of every API call and a read-only system catalog with the audit log and job runs as Iceberg tables. The web console covers all of it. Ingestion connectors, data quality and lineage are designed but not built; each guide says which phase it belongs to. See the [release notes](/release-notes/phase-4/).

Authentication is the one deliberate gap: until ADR-016 is decided, only static development tokens exist, and the metastore refuses them on anything but a loopback address. Nothing here is deployable yet.

## Next steps

- [Quickstart (local stack)](/get-started/quickstart-local-stack/) - run the metastore, a job and a served mart on your machine.
- [Concepts](/get-started/concepts/) - planes, securables, jobs and marts.
- [Glossary](/reference/generated/glossary/) - every component and what it does.
