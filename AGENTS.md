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
3. **Don't commit during implementation.** Leave changes in the working tree
   for the user to review.
4. **Back up before touching a database**, and confirm destructive operations
   with the user.
5. **English** for code, comments, docs and commit messages.

## Where context lives

- `CLAUDE.md` — index and working agreement (always read).
- `docs/claude/*.md` — topical briefs (read when relevant).
- `docs/claude/journal.md` — incident stories behind the rules.
- `contracts/architecture.yaml` — principles, ADRs, open decisions.
