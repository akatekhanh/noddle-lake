---
title: Phase 2
description: Work runs where the data is - data-plane agents, workspaces and bindings, SCIM groups, and marts served from ClickHouse through the query gateway.
---

**Shipped 2026-12-11.** Phase 2 moves work to the data plane and makes isolation real: agents dial out, claim jobs and run them in DuckDB workers; gold tables are copied into ClickHouse at a pinned snapshot and served through the query gateway; workspaces, catalog bindings and groups decide who reaches what.

## What is new

- **Workspaces** (`/api/1.0/lake/workspaces`): members and workspace admins; a non-member is denied every call in a workspace. The calling workspace travels in the token.
- **Catalog isolation**: `ISOLATED` catalogs with read-write and read-only workspace bindings, enforced inside the OpenFGA model.
- **SCIM groups** (`/api/2.0/preview/scim/v2/Groups`): membership is read from the directory at check time, never from token claims.
- **`EXTERNAL USE SCHEMA`**: grantable only by the catalog owner.
- **Scheduler and agent stream**: the metastore serves `AgentControl` over gRPC with mutual TLS; claims use `SKIP LOCKED`, leases are renewed by heartbeat and a sweeper returns expired jobs to `pending`; each claimed job gets a signed, short-lived catalog token.
- **Data-plane agent** (`crates/agent`): dials out only, claims within its free slots, runs `lake-worker`, reconnects with backoff. `dev/pki.sh` creates the dev CA.
- **Serving**: `createMart` and `refreshMart` queue `serve_copy` jobs pinned to a snapshot; the worker exports the snapshot under the same lockdown and the agent swaps it into ClickHouse atomically, under a per-workspace read-only user.
- **Query gateway** (`crates/query-gateway`): data-token authentication, a single checked `SELECT` over the workspace's marts, OpenFGA checks with the calling-workspace tuple, and no serving credential ever in a response.
- **Readable Rust**: the style limits in the contract are enforced by clippy and guarded by a contract test.

## Exit criteria met

- Two agents claiming the same job never both succeed; a killed agent's job returns to `pending` after its lease and a second agent finishes it with its attempt count kept.
- A submitted SQL job goes `pending`, `running`, `succeeded` through an agent, as its run-as principal.
- The agent connects only outward; a test proves the control plane has no route or client that dials an agent.
- Isolated catalogs answer only bound workspaces; read-only bindings deny writes; non-members are denied.
- Removing a principal from a group revokes the group's grants on the next request.
- A mart equals its lake table at the pinned snapshot and changes only on refresh; the gateway returns rows only to callers who may `SELECT` the source, and never a ClickHouse credential.

## Defaults still in use

- ADR-016 open: development tokens stand in for OIDC; groups come from SCIM calls, not an identity provider.
- ADR-020 open: workers run as unsandboxed local processes in development.
- ADR-017 open: Docker Compose for local development only.

## Next: phase 3

Phase 3 brings operational Postgres with synced tables and the change feed, row filters and column masks, and hybrid deployment.

## Next steps

- [Quickstart (local stack)](/get-started/quickstart-local-stack/) - run phase 2 end to end.
- [Dashboards and the query gateway](/guides/data-warehousing/dashboards-and-the-query-gateway/) - the serving path.
- [Workspaces and bindings](/guides/governance/workspaces-and-bindings/) - isolation in practice.
