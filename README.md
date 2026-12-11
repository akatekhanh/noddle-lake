# noddle-lake

Noddle Lake: a unified data & governance platform, rebuilt from scratch with a Rust backend
and a React web UI.

Scope: connect sources, ingest into an object-store lakehouse, transform through
medallion layers (raw → staging → intermediate → mart), check data quality,
catalog assets and trace lineage, schedule work, and serve dashboards and
AI-assisted analysis — with workspace-level isolation throughout.

## Status

Early. The repository holds the design as a contract bundle; there is nothing
to build or run yet.

The design lives in [`contracts/`](contracts/), not in this README:
[`business-spec.yaml`](contracts/business-spec.yaml) (domain and privileges),
[`openapi.yaml`](contracts/openapi.yaml) (API) and
[`architecture.yaml`](contracts/architecture.yaml) (components, deployment
modes, decisions). Diagrams generated from them are in
[`assets/diagrams/`](assets/diagrams/).

## Layout

| Path | What it holds |
|------|---------------|
| `CLAUDE.md` | Index for AI coding agents: working agreement and pointers |
| `AGENTS.md` | The same rules for non-Claude agents |
| `contracts/` | The design as data: domain spec, API, architecture (single source of truth) |
| `tests/test_spec.py` | Guards that keep the contracts consistent |
| `assets/diagrams/` | Diagrams generated from the contracts (`.svg` + editable `.excalidraw`) |
| `docs/claude/` | Conventions and incident journal |

## License

No license has been chosen yet, so all rights are reserved for now.
