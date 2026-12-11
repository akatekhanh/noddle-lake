---
title: Audit
description: Planned - an audit log of access and administrative actions.
---

:::caution[Planned]
The audit log is part of the governance capability (`CAP-GOVERN`) but is not built, and no rollout phase schedules it yet (`architecture.yaml#rollout` covers phases 1 to 3).
:::

## Intended design

The audit log records who did what to which securable: grants and revokes, ownership transfers, workspace and group changes, and data access, including the case the ownership rules single out - an owner granting itself access to data it manages. In BYOC, our engineers' just-in-time access to system tables is meant to be audited and time-bound as well. Because the metastore is the single source of truth for securables and grants, and every change commits with its authorization tuples in one transaction, those transactions are the natural point to record each change.

## What you can inspect today

- Current grants: `getPermissions` on a catalog, schema or table.
- Workspace members and catalog bindings: `listWorkspaceMembers`, `getBindings`.
- Group membership: the SCIM Groups API.
- Job history: each job keeps its owner, run-as principal, attempts, timestamps and error.
- Service logs: the metastore, agent and gateway log to standard output (`RUST_LOG` sets the level).

## Next steps

- [Privileges and ownership](/guides/governance/privileges-and-ownership/) - read current grants.
- [Jobs and schedules](/guides/data-engineering/jobs-and-schedules/) - what a job records.
- [Phase 2 release notes](/release-notes/phase-2/) - what is built now.
