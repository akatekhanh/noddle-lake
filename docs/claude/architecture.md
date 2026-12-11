# Architecture brief

Tier-2 reference. Read it when scoping a feature, deciding where code goes, or
writing an ADR. Decisions themselves live in `contracts/architecture.yaml`;
this brief says what the platform must do and which ideas are worth keeping.

## Capability map

What the platform covers when complete. Order is not build order.

| Area | What it does |
|------|--------------|
| Sources & ingestion | Connect databases, files, spreadsheets, documents and APIs; land data in the raw layer with source-neutral types |
| Transform | SQL models and multi-step pipelines that move data raw → staging → intermediate → mart |
| Data quality | Declarative rules, scheduled scans, results history |
| Catalog & metadata | Three-level names (catalog.schema.table), schemas, stats, owners, tags |
| Lineage | Table- and column-level lineage derived from transforms |
| Scheduling | Cron and dependency triggers, retries, catch-up, one central schedule store |
| Exports | Push mart data to external databases and sheets |
| Dashboards | Charts and dashboards over mart data, scheduled delivery |
| Governance | Workspaces with isolation, roles, fine-grained permissions, audit log |
| Compute | Manage engines and clusters, track and cap cost |
| Semantic layer | Entities, metrics, relationships, a knowledge base over the catalog |
| AI assistance | Copilot and agents that use the catalog and semantic layer as tools |
| Workspace tools | SQL editor and notebooks |

## Ideas carried over

These held up in the earlier platform. They are proposals here, not rules,
until accepted in the contract.

- **Control plane / data plane split** (P-PLANE-01). The API stays fast and
  never blocks on long work; workers do the heavy lifting.
- **Jobs as rows.** Long-running work is a job record: `pending` → claimed by
  a worker (row lock with skip-locked semantics or an equivalent) → running →
  finished, with per-job logs the UI can stream.
- **Medallion layers.** `raw` (untouched landing), `staging` (cleaned, 1:1
  with source), `intermediate` (business logic, joins), `mart` (`fct_*`,
  `dim_*`, ready to consume).
- **Workspace isolation everywhere** (P-TENANT-01), enforced in the metadata
  store as well as in code.
- **One source of truth per concept** (P-SOT-01). The earlier platform lost
  schedules that were armed from two places.
- **One relational store for metadata**, including graphs (adjacency lists)
  and embeddings, before reaching for a separate graph or vector database.

## Where code goes

Not decided yet. The first code PR adds the top-level layout here and the
ownership map in the contract.
