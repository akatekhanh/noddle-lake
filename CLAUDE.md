# CLAUDE.md

Guidance for Claude Code in this repository. Other coding agents read `AGENTS.md`,
which points back here.

This file is the **Tier-1 index**: only what must be in context every session —
the project one-liner, the working agreement, and pointers. The design itself
lives in the **contract bundle** (`contracts/`, contract-first); this file
points at it and never restates it.

## Status

Repository set up on 2026-12-11. **No product code yet.** The stack is decided
(decided ADRs in `contracts/architecture.yaml#decisions`); the rest are
`status: open` ADRs, each with a `default_if_unresolved`. Phase 1 is
`architecture.yaml#rollout.phase_1`.

- **Gate today:** `uv run --with pytest --with pyyaml --with jsonschema pytest tests/test_spec.py -q`
  (contract guards) and the contract-first audit
  (`architecture.yaml#commands`).
- **Diagrams:** `assets/diagrams/*.svg`, with editable `.excalidraw` files, are generated from
  the contracts by local tooling in `.local/diagrams/` (`uv run --with
  playwright==1.64.0 --with pyyaml python .local/diagrams/build.py`).
  Regenerate them after changing `components`, `data_paths` or `offerings`.

When the first runnable piece lands, add here: how to run it, which ports it
uses, and the full pre-commit gate.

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

None assigned yet. Other repos on the shared dev machine already hold ports;
check the workspace map (`../CLAUDE.md`) before picking any, then list them
here.
