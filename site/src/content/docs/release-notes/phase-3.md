---
title: Phase 3
description: Row filters and column masks, operational Postgres with synced tables and change feeds, and hybrid mode with no storage credential in the control plane.
---

Phase 3 is complete: every exit criterion in `architecture.yaml#rollout.phase_3` is covered by a passing test.

Phase 3 takes governance inside a table and across planes: policies that change what each caller sees, Postgres kept in step with the lake in both directions, and a hybrid mode in which the control plane holds no storage credential at all.

## Shipped

### Row filters and column masks

- **Policies on tables** (`/api/1.0/lake/tables/{full_name}/row-filter` and `/column-masks/{column}`): at most one row filter per table and one mask per column, set and removed by `MANAGE` holders only; a change applies to the next query (AC-POL-04).
- **A checked expression language**: column names, literals, comparisons, boolean logic, `IN`, `IS NULL`, `LIKE`, `CASE`, arithmetic, `current_user()` and `is_account_group_member()`. Anything else is refused when the policy is set.
- **No role exemption**: owners and admins are filtered like everyone else; exemptions are written into the expression with `is_account_group_member()`.
- **Policy layer** in the metastore process: compiles policies per principal, with identity and group membership resolved from the directory and constants folded; inert policies are left out.
- **Query gateway rewrite**: on every query the gateway calls `resolvePolicies` with the caller's data token and rewrites each mart reference - in joins, subqueries and CTEs - into a filtered, masked subquery, built as a parsed syntax tree. Masked values are what the caller's own filters, groups and sorts see (AC-POL-01, AC-POL-02).
- **Credential rule**: external engines never get storage credentials for a table with a policy (AC-CRED-02); internal jobs get them only when every policy is inert for the run-as principal (AC-POL-03).

### Operational Postgres

- **Database instances** (`/api/1.0/lake/database-instances`): a workspace object with a `CAN_USE` / `CAN_MANAGE` / `IS_OWNER` ladder, provisioned by an `oltp_provision` job in the data plane. The dev stack adds a Postgres 17 server with logical decoding on port 5443.
- **`crates/oltp`**: the `OltpProvider` interface and its dev-server implementation, wire protocol only (ADR-014).
- **Synced tables** (`/api/1.0/lake/synced-tables`): `sync_table` jobs copy a lake table into Postgres at a pinned snapshot and swap it in atomically; `TRIGGERED` mode refreshes to the current snapshot on request (AC-OLTP-01). Creating one needs `MANAGE` on the source and `CAN_MANAGE` on the instance, and is refused for a source with a row filter or column mask (AC-OLTP-03).
- **Change feeds** (`/api/1.0/lake/change-feeds`): `change_feed` jobs read a Postgres table's changes through core logical decoding and `MERGE` them into a lake table, committing the last applied LSN as the table property `noddle.change-feed.lsn` in the same Iceberg commit; the slot advances only afterwards, so a replay after a crash leaves the same table (AC-OLTP-02).
- **API**: every phase-3 operation moved from `x-planned-operations` into `paths`.

### Hybrid mode

- **A storage-free metastore** (`LAKE_DEPLOYMENT_MODE=hybrid`; the default is `saas`): it refuses to start with any S3, STS or AWS setting; only the bucket name `LAKE_S3_BUCKET`, part of every table location, stays. It needs an Ed25519 signing key (`LAKE_GRANT_SIGNING_KEY`, a PKCS#8 PEM file) and the agent stream server.
- **Signed grants instead of credentials**: where the metastore would vend credentials - the Iceberg `loadTable` config and the Unity Catalog credential responses - it returns a `noddle.storage-grant`, a `StorageGrant` (`contracts/agent.proto`) followed by its Ed25519 signature (AC-HYB-01).
- **The agent mints**: the agent holds the S3 and STS identities and the public key (`LAKE_GRANT_PUBLIC_KEY`). Its workers reach the catalog through a catalog proxy bound to loopback only (`LAKE_AGENT_CATALOG_PROXY`, default port 8492), which verifies each grant and swaps it for STS credentials scoped to the grant's prefix and access.
- **Metadata relay**: the metastore relays Iceberg metadata file writes and reads over the agent's own stream (`WriteMetadata`, `ReadMetadata`) to the most recently connected agent that announced the `metadata_relay` capability, with a 15-second timeout. The agent accepts only `*.metadata.json` files under a `/metadata/` path.
- **External engines are refused**: in hybrid an external engine asking for storage access gets `PERMISSION_DENIED` (see [User-facing messages](/reference/generated/error-codes/#user-facing-messages)).
- **`dev/pki.sh`** also writes the dev grant key pair, `dev/pki/grant-signing-key.pem` and `dev/pki/grant-public-key.pem`, and prints the `LAKE_GRANT_*` lines.
- **Proven end to end** (`crates/e2e/tests/phase3_hybrid.rs`): SQL jobs, marts and gateway queries work unchanged; the relayed files are plain Iceberg metadata; socket sampling shows the metastore opens no connection to RustFS, ClickHouse or OLTP Postgres; external callers get 403; and the agent listens on loopback only (AC-HYB-01, AC-BOUND-01).

See [Run in hybrid mode](/guides/admin/deployment-modes/#run-in-hybrid-mode) and [Data boundary](/guides/security/data-boundary/#hybrid-no-storage-credential-in-the-control-plane).

## Scope cuts

- Synced tables in `SNAPSHOT` and `TRIGGERED` modes only; continuous mode later.
- No Postgres credentials from the API; per-principal Postgres roles derived from grants later.
- A change feed does not backfill rows that existed before its first run.
- Deleting a synced table or change feed keeps its Postgres table, slot and publication until the instance is dropped.
- No endpoint yet to grant `CAN_USE` or `CAN_MANAGE` on a database instance.
- One development Postgres server stands in for CloudNativePG until packaging (ADR-017) is decided.
- In hybrid, external engines get no storage credentials; a customer-side catalog endpoint for them comes later.
- Hybrid runs as separate local processes, not separate networks or images; containerised topologies wait for ADR-017.
- In hybrid the metastore keeps one storage setting, the bucket name, because it is part of every table location; it holds no key.
- Agent-minted credentials live as long as the grant has left, but never less than 900 seconds (the STS minimum), so they can outlive a nearly expired grant by up to 15 minutes.
- The metadata relay uses the most recently connected agent; per-workspace agent routing comes later.

## Defaults still in use

- ADR-019 open: in hybrid the metastore and its governance services stay in the control plane, holding M1 only.
- ADR-016, ADR-017 and ADR-020 as in phase 2.

## Next steps

- [Privileges and ownership](/guides/governance/privileges-and-ownership/#row-filters-and-column-masks) - write row filters and column masks.
- [Synced tables](/guides/oltp/synced-tables/) - synced tables and change feeds.
- [Quickstart (local stack)](/get-started/quickstart-local-stack/#7-optional-try-a-row-filter) - try a row filter.
- [Deployment modes](/guides/admin/deployment-modes/#run-in-hybrid-mode) - run the local stack in hybrid mode.
