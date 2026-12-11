# AGENTS.md

For coding agents other than Claude Code (Codex, Gemini CLI, Cursor, …).

**`CLAUDE.md` is the canonical context file. Read it first.** This file only
repeats the rules that must never be missed. When a cross-cutting fact changes,
update `CLAUDE.md` and mirror it here.

## Must-follow rules

1. **This repository is public.** No credentials, tokens, `.env` files, real
   hostnames or IPs, or customer data. Never copy code, docs, schemas or names
   from private or company repositories.
2. **Decisions before code.** New languages, frameworks, services or major
   dependencies are recorded as ADRs in `contracts/architecture.yaml` first.
   While an ADR is `open`, the files in its `affects` list must not exist.
3. **Contracts are the source of truth.** `contracts/*.yaml` win over any
   prose. If one looks wrong, report it; never edit it to fit your code.
4. **Don't commit during implementation.** Leave changes in the working tree
   for the user to review.
5. **Back up before touching a database**, and confirm destructive operations
   with the user.
6. **English** for code, comments, docs and commit messages.

## Where context lives

- `CLAUDE.md` — index and working agreement (always read).
- `contracts/business-spec.yaml` — domain: actors, privileges, job lifecycle, AC.
- `contracts/openapi.yaml` — API surface.
- `contracts/architecture.yaml` — principles, components and placement per
  deployment mode, data paths, risks, ADRs, rollout.
- `tests/test_spec.py` — guards that keep the contracts consistent.
- `docs/claude/conventions.md`, `docs/claude/journal.md` — conventions and
  incident stories.
