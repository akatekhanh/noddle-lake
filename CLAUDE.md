# CLAUDE.md

Guidance for Claude Code in this repository. Other coding agents read `AGENTS.md`,
which points back here.

This file is the **Tier-1 index**: only what must be in context every session —
the project one-liner, the working agreement, and pointers. The design itself
lives in the **contract bundle** (`contracts/`, contract-first); this file
points at it and never restates it.

## Status

Phases 1-10 built (2026-12-12; phases 1-3 shipped 2026-12-11): Rust
metastore (Unity Catalog incl. volumes, functions, models, credentials,
locations, connections; Iceberg REST, OpenFGA, STS vending), accounts and
tenancy (platform console, data planes, agent registry), computes and
engines (DuckDB native, Spark/Trino attached, ADR-027/028), workflows,
SQL warehouse statements and query history, OLTP daily ops, the
Databricks-style permission model (identities, entitlements, permissions
API, compute policies, secret scopes, tokens), and the AI platform
(`crates/ai-gateway`, serving endpoints, vector search, ADR-026). Data-plane
crates: DuckDB worker, agent, query gateway, AI gateway, ClickHouse
serve-copy, operational Postgres. The web console (`web/`, Next.js) has
three zones (`architecture.yaml#web_app.zones`): platform, account and
workspace consoles. Open risks: R-12 to R-15. Open ADRs keep their
`default_if_unresolved`.

- **Run locally:** `dev/up.sh [--saas|--hybrid] [--no-web] [--restart]` starts
  everything (compose, bootstrap/pki when missing, one build into `target/b`,
  metastore, agent-1, query + AI gateways, web console on 3470; `--byoc` adds a
  byoc deployment; pids `.local/run/`, logs
  `.local/logs/`). `dev/smoke.sh` runs a job + mart + gateway query;
  `dev/seed-personas.sh [--check]` seeds the dev personas as Keycloak users
  and directory principals (`web/src/lib/session/dev-personas.json`; prints their
  emails; every console signs in through Keycloak SSO; `up.sh --no-seed` skips);
  `dev/status.sh`; `dev/down.sh [--all]`. Manual steps: the quickstart appendix.
- **Gate before commit:**
  - `uv run --with pytest --with pyyaml --with jsonschema pytest tests/test_spec.py -q`
  - `docker run --rm -v "$PWD/authz:/authz" openfga/cli model test --tests /authz/model.fga.yaml`
  - `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings`
  - `set -a; . ./.env; set +a; cargo test --workspace` (needs the dev stack)
  - `cd web && npm run lint && npm run typecheck && npm test && npm run build`;
    `E2E_BASE_URL=http://localhost:3470 npx playwright test` against `dev/up.sh`
- **Diagrams:** `assets/diagrams/*.svg`, with editable `.excalidraw` files, are generated from
  the contracts by local tooling in `.local/diagrams/` (`uv run --with
  playwright==1.64.0 --with pyyaml python .local/diagrams/build.py`).
  Regenerate them after changing `components`, `data_paths` or `offerings`.

## What this is

A unified data & governance platform: connect sources, ingest into an
object-store lakehouse, transform through medallion layers, check quality,
catalog assets and trace lineage, schedule work, and serve dashboards and
AI-assisted analysis — with workspace-level isolation throughout.

It is a from-scratch rebuild of an earlier platform written in Python. That code
is **not** in this repo and must not be copied in (see Public repo rules).
Ideas carry over; text, code and schemas do not.

Stack (decided): Rust backend; Unity Catalog-compatible metastore; OpenFGA;
single-node DuckDB compute; Iceberg tables; ClickHouse serving; RustFS or S3
storage; Postgres on CloudNativePG for OLTP; React UI; SaaS, hybrid and BYOC.

## Memory tiers

The repo's context is split by how often it is needed, not by topic.

| Tier | Role | Where | Authorship |
|------|------|-------|------------|
| **1. Index** (always loaded) | Working agreement, one-liner, pointers | this file | Human |
| **2. Contracts** (on demand) | Domain, API, architecture as data, guarded by tests | `contracts/*.yaml` | Human; agents report problems, never edit |
| **2b. Briefs** (on demand) | Conventions and incident journal | `docs/claude/*.md` | Human (Claude edits only when asked) |
| **3. Cold storage** | Specs and plans for work that has shipped | git history | Frozen |

- **Episodic memory** lives in `docs/claude/journal.md`: one entry per incident
  or surprise. The one-line rule an incident produces goes into the Working
  agreement below; the story stays in the journal.
- **The contract bundle** is the single source of truth:
  - `contracts/business-spec.yaml`: actors, offerings, securables, privilege
    matrix, job state machine, errors, acceptance criteria. Technology-free.
  - `contracts/openapi.yaml`: the API surface; unbuilt operations sit under
    `x-planned-operations`.
  - `contracts/architecture.yaml`: principles, ownership, planes, components
    and their placement per mode, data paths, risks, decisions (ADRs),
    rollout.
  - `tests/test_spec.py` keeps the three files consistent (P-META-01).
  - Never keep a prose `.md` copy of anything in `contracts/`.

**Rules for keeping this index small:**

1. Cap this file at about 200 lines. A machine-checkable fact goes in
   `contracts/` with a guard; only conventions and stories go in
   `docs/claude/`.
2. A fact belongs here only if it must be in context every session.
3. Don't recreate Tier 3. Once a feature ships, its plan is deleted; the code
   is the truth and git history keeps the plan
   (`git log --diff-filter=D -- docs/`).
4. Don't add new folders under `docs/`. A rule Claude needs goes here; a
   design fact goes in `contracts/`.

## Where to read

| File | Read it when |
|------|--------------|
| `contracts/architecture.yaml` | Scoping a feature, deciding where code goes, any cross-layer or cross-plane change, writing an ADR |
| `contracts/business-spec.yaml` | Anything about privileges, ownership, workspaces, jobs or user-facing messages |
| `contracts/openapi.yaml` | Adding or changing an endpoint |
| `docs/claude/conventions.md` | Adding files or folders, naming, commits, any UI work |
| `docs/claude/journal.md` | After an incident, or before touching an area that has a story |

## Public repo rules

This repository is **public**.

- Never commit credentials, tokens, `.env` files, real hostnames or IP
  addresses, or customer data. Dev-only defaults go in `.env.example` with
  obvious placeholder values.
- Never copy code, docs, schemas, fixtures or names from private or company
  repositories. Re-derive from first principles.
- Private local notes go in `.local/` (gitignored).
- Before every push: review `git diff --cached`, and run a secret scan
  (`gitleaks` if installed).

## Working agreement (Claude)

- **Don't commit during implementation.** Change the working tree and stop;
  the user reviews `git diff` and commits. When asked to commit, make one
  commit for the whole change set.
- **Decisions before code.** A new language, framework, service or major
  dependency gets an ADR in `contracts/architecture.yaml#decisions` first
  (`status: open`, with `resolution_criteria`, `default_if_unresolved` and
  `affects`). Only the user moves it to `decided`. While an ADR is open, no
  file in its `affects` list may exist (guarded).
- **Contracts first.** Spec, then contract, then code. A PR that implements a
  planned operation moves it from `x-planned-operations` to `paths`. If the
  contract looks wrong, report it; don't edit it.
- **Back up before touching a database.** Drop, truncate, reset, `down -v`,
  downgrade, bulk delete/update, restore: take a dump into `.local/backups/`,
  verify it, and confirm in chat first — even when a flag says "confirm".
- **Code-review fixes: just fix.** When the user says to fix review findings,
  apply them, run the tests, push. Stop to ask only if a fix needs an
  architectural decision, the finding is wrong on inspection, or you find an
  unrelated bug.
- **Verify before claiming done.** Run the real gate (see Status once it
  exists) and show its output.
- **Small files.** Keep source files under about 500 lines; split by
  responsibility.
- **English** for code, comments, docs and commit messages.

## Dev ports

All bound to 127.0.0.1 (values in `.env.example`): Postgres 5442, OpenFGA
8090 (HTTP) / 8091 (gRPC), RustFS 9100 (S3 + STS) / 9101 (console),
ClickHouse 8123, OLTP Postgres 5443, Redpanda 19092 (Kafka) / 18081 (schema registry) / 19644 (admin), metastore 8480, agent stream 8490 (gRPC + mTLS), agent catalog proxy 8492 (loopback, hybrid), query
gateway 8485, AI gateway 8487, web console 3470, Keycloak 8470, Mailpit 8471 (UI) / 8472 (SMTP); the `--byoc` deployment uses metastore 8580, agent stream 8590, gateway 8585. The e2e harness starts its own copies on 8481, 8491, 8486 and 8488 (AI gateway); its byoc site uses 8586 and 8588.
