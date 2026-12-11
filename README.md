# noddle-lake

Noddle Lake: a unified data & governance platform, rebuilt from scratch with a Rust backend
and a React web UI.

Scope: connect sources, ingest into an object-store lakehouse, transform through
medallion layers (raw → staging → intermediate → mart), check data quality,
catalog assets and trace lineage, schedule work, and serve dashboards and
AI-assisted analysis — with workspace-level isolation throughout.

## Status

Early. The repository holds project context and architecture decisions only;
there is nothing to build or run yet.

## Layout

| Path | What it holds |
|------|---------------|
| `CLAUDE.md` | Index for AI coding agents: working agreement and pointers |
| `AGENTS.md` | The same rules for non-Claude agents |
| `docs/claude/` | Topical briefs: architecture, conventions, incident journal |
| `contracts/architecture.yaml` | Principles, ADRs and open decisions |

## License

No license has been chosen yet, so all rights are reserved for now.
