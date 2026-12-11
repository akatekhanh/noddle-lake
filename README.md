# noddle-lake

Noddle Lake: a unified data & governance platform, rebuilt from scratch with a Rust backend
and a React web UI.

Scope: connect sources, ingest into an object-store lakehouse, transform through
medallion layers (raw → staging → intermediate → mart), check data quality,
catalog assets and trace lineage, schedule work, and serve dashboards and
AI-assisted analysis — with workspace-level isolation throughout.

## Status

Phases 1 and 2 are built; phase 3 (row filters and masks, operational
Postgres sync, hybrid mode) is in progress. What exists today: a Rust
metastore (Unity Catalog subset, Iceberg REST, OpenFGA checks, STS
credential vending, workspaces, bindings, groups, scheduler), a DuckDB worker,
an outbound-only data-plane agent, ClickHouse serving through a query gateway,
and end-to-end tests. There is no web UI yet.

The design lives in [`contracts/`](contracts/), not in this README:
[`business-spec.yaml`](contracts/business-spec.yaml) (domain and privileges),
[`openapi.yaml`](contracts/openapi.yaml) (API),
[`architecture.yaml`](contracts/architecture.yaml) (components, deployment
modes, decisions, rollout) and [`agent.proto`](contracts/agent.proto)
(data-plane agent stream). Diagrams generated from them are in
[`assets/diagrams/`](assets/diagrams/).

To run it locally, see the Quickstart in the docs site
(`cd site && npm install && npm run dev`, then open
`http://localhost:4321/get-started/quickstart-local-stack/`) or the run
section of [`CLAUDE.md`](CLAUDE.md).

## Layout

| Path | What it holds |
|------|---------------|
| `contracts/` | The design as data: domain spec, API, architecture, agent protocol (single source of truth) |
| `crates/` | Rust: `metastore`, `worker`, `agent`, `query-gateway`, `oltp`, `e2e` |
| `authz/` | OpenFGA model and its tests |
| `dev/` | Local development stack (compose), bootstrap and dev CA scripts |
| `site/` | Documentation site (Astro Starlight); reference pages are generated from `contracts/` |
| `tests/test_spec.py` | Guards that keep the contracts and the code consistent |
| `assets/diagrams/` | Diagrams generated from the contracts (`.svg` + editable `.excalidraw`) |
| `CLAUDE.md`, `AGENTS.md` | Index and rules for AI coding agents |
| `docs/claude/` | Conventions and incident journal |

## License

[Apache-2.0](LICENSE).
