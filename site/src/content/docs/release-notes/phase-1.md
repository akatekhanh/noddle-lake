---
title: Phase 1
description: The governance path end to end - a Rust metastore with OpenFGA checks, Iceberg REST and credential vending, and DuckDB querying through it.
---

**Shipped 2026-12-11.** Phase 1 proves the governance path in one vertical slice: a Rust metastore that serves the Unity Catalog subset and an Iceberg REST catalog, checks OpenFGA on every call, and vends short-lived storage credentials, with DuckDB (embedded in a Rust worker) reading and writing Iceberg tables on RustFS through it.

## What is new

- **Metastore** (`crates/metastore`): catalogs, schemas, tables and permissions over the Unity Catalog API; the Iceberg REST catalog built into the metastore (ADR-021 default) with atomic commits; jobs as rows with the business state machine. Every route makes exactly the checks its `x-authz` declares, and a contract test compares routes and checks with `openapi.yaml`.
- **Authorization**: the OpenFGA model (`authz/model.fga`) with direct, inherited and effective relations per securable, and model tests. Grants and their tuples commit in one transaction through an outbox and apply before the response, so a revoke denies the next request.
- **Credential vending**: STS `AssumeRole` on RustFS with an inline session policy per table prefix; credentials expire within one hour.
- **Tenancy**: forced Postgres row-level security on tenant tables, keyed on per-transaction settings.
- **DuckDB worker** (`crates/worker`): DuckDB 2.0 embedded, attaches the catalog with vended credentials and no client-side storage settings, applies a lockdown policy, retries commits rejected by a concurrent writer.
- **Dev stack**: Docker Compose with Postgres, OpenFGA, RustFS (and ClickHouse for phase 2); `dev/bootstrap.sh` prepares storage.
- **Decisions**: Postgres for the metastore and job queue (ADR-015), Apache-2.0 (ADR-018), this documentation site (ADR-022).

## Exit criteria met

- Privilege semantics covered by tests: usage on ancestors, inheritance to future children, owners without data access, revoke on the next request, complete paging, credential scope and expiry.
- DuckDB's Iceberg `ATTACH` to our endpoint works unchanged, and takes the storage endpoint from `loadTable` with no secret of its own.
- A RustFS credential with a prefix session policy is denied a sibling prefix.
- `enable_external_access=false` still permits storage reads.
- Two concurrent `MERGE`s on one table: one commits, one retries.

## Not in this phase

- Managed tables only: no external locations, external tables or storage credentials.
- One metastore per account.
- Development tokens only (ADR-016 open).

## Next steps

- [Phase 2](/release-notes/phase-2/) - agents, workspaces and serving.
- [Quickstart (local stack)](/get-started/quickstart-local-stack/) - run it.
- [Catalog model](/guides/governance/catalog-model/) - the objects phase 1 serves.
