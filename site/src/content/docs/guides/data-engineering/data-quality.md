---
title: Data quality
description: Planned - declarative quality rules, scheduled scans and a history of results.
---

:::caution[Planned]
Declarative quality rules are designed but not built. To profile a table and track drift today, use a [quality monitor](/guides/data-engineering/quality-monitors/).
:::

## Intended design

Quality (`CAP-QUALITY`) is declarative rules attached to catalog tables, run as scans on a schedule, with a history of results per rule. A scan is a job of kind `quality_scan` - the kind already exists in the job API, but no agent runs it yet - so it runs in the data plane as a DuckDB job under its run-as principal and reads only what that principal may `SELECT`. Results are summaries, not rows: like every job result they must not carry table data back to the control plane (P-BOUNDARY-01).

## What works today

You can express a check as a `sql` job and read its outcome from the job's status: a statement that fails (for example, a query that errors when a condition is violated) fails the job.

## Next steps

- [Quality monitors](/guides/data-engineering/quality-monitors/) - profile and drift metrics on a schedule.
- [Jobs and schedules](/guides/data-engineering/jobs-and-schedules/) - run checks as SQL jobs.
- [Transform with SQL](/guides/data-engineering/transform-with-sql/) - what SQL jobs can do.
- [Phase 2 release notes](/release-notes/phase-2/) - what is built now.
