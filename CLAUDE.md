# CLAUDE.md

Guidance for Claude Code in this repository. Other coding agents read `AGENTS.md`,
which points back here.

This file is the **Tier-1 index**: only what must be in context every session —
the project one-liner, the working agreement, and pointers into the Tier-2 briefs.

## Status

Repository set up on 2026-12-11. **There is no code yet.** The only stack decision
so far is ADR-001 (Rust backend) in `contracts/architecture.yaml`; everything else
is listed there under `open_decisions`.

When the first runnable piece lands, replace this section with: how to run it,
how to test it, which ports it uses, and what the pre-commit gate is.

## What this is

A unified data & governance platform: connect sources, ingest into an
object-store lakehouse, transform through medallion layers, check quality,
catalog assets and trace lineage, schedule work, and serve dashboards and
AI-assisted analysis — with workspace-level isolation throughout.

It is a from-scratch rebuild of an earlier platform written in Python. That code
is **not** in this repo and must not be copied in (see Public repo rules).
Ideas carry over; text, code and schemas do not.

Planned stack: Rust backend (ADR-001, accepted). Web UI in React — Next.js or a
plain SPA is still open. Storage, compute engine, metadata store, job queue,
auth and deployment are all open.

## Memory tiers

The repo's context is split by how often it is needed, not by topic.

| Tier | Role | Where | Authorship |
|------|------|-------|------------|
| **1. Index** (always loaded) | Working agreement, one-liner, pointers | this file | Human |
| **2. Reference** (on demand) | Topical briefs, read when relevant | `docs/claude/*.md` | Human (Claude edits only when asked) |
| **3. Cold storage** | Specs and plans for work that has shipped | git history | Frozen |

- **Episodic memory** lives in `docs/claude/journal.md`: one entry per incident
  or surprise. The one-line rule an incident produces goes into the Working
  agreement below; the story stays in the journal.
- **Machine-checked contracts** live in `contracts/architecture.yaml`: ownership,
  layering principles and their current violations, ADRs, open decisions.
  Read it before any cross-layer change. From the first code PR on, a test
  enforces it (principle P-META-01).

**Rules for keeping this index small:**

1. Cap this file at about 200 lines. If something is needed only sometimes,
   move it to `docs/claude/<topic>.md` and leave a pointer here.
2. A fact belongs here only if it must be in context every session.
3. Don't recreate Tier 3. Once a feature ships, its plan is deleted; the code
   is the truth and git history keeps the plan
   (`git log --diff-filter=D -- docs/`).
4. Don't add new folders under `docs/`. A machine-checkable fact goes in
   `contracts/`, a rule Claude needs goes here, a topical brief goes in
   `docs/claude/<topic>.md`.

## Briefs (`docs/claude/`)

| Brief | Read it when |
|-------|--------------|
| `architecture.md` | Scoping a feature, deciding where code goes, writing an ADR |
| `conventions.md` | Adding files or folders, naming, commits, any UI work |
| `journal.md` | After an incident, or before touching an area that has a story |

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
  dependency gets an ADR entry in `contracts/architecture.yaml` first
  (`proposed`), and the user moves it to `accepted`.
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
