---
title: Lineage
description: Planned - table- and column-level lineage derived from transforms.
---

:::caution[Planned]
Lineage is designed but not built, and no rollout phase schedules it yet (`architecture.yaml#rollout` covers phases 1 to 3). The API lists it among operations for later phases.
:::

## Intended design

Lineage (`CAP-LINEAGE`) records table- and column-level edges derived from the transforms that run as jobs, so it is captured where the SQL runs rather than declared by hand. Lineage edges are M1 metadata - names and relationships, not values - so they may live in the metastore in every deployment mode. The API will sit with the other extensions under `/api/1.0/lake` (ADR-003 layer 3), attached to the same securables that carry ownership and grants (ADR-004).

## Next steps

- [Transform with SQL](/guides/data-engineering/transform-with-sql/) - the jobs lineage will be derived from.
- [Deployment modes reference](/reference/generated/deployment-modes/#metadata-tiers) - M1 and M2 metadata.
- [Catalog model](/guides/governance/catalog-model/) - the securables lineage will attach to.
