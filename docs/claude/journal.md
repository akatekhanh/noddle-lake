# Journal — episodic memory

One entry per incident or surprise, newest first. The story stays here; the
one-line rule it produces goes into `CLAUDE.md` → Working agreement, with a
pointer back to the entry.

Entry format:

```markdown
## YYYY-MM-DD — short title

- **What happened:** symptoms, and how it was noticed.
- **Why:** the root cause.
- **Fix:** what changed (commit or PR).
- **Rule:** the line added to CLAUDE.md, or "none".
```

## 2026-12-20 — every read after a write took 20 s in a big account

- **What happened:** in the dev `qa-tenant` (about 530 workspaces attached
  to its metastore, 200 catalogs on a page), `/me`, `listCatalogs` and
  `listConnections` took 13-35 s for 10 s after any write, and `/me`
  sometimes failed with a 500 (idle-in-transaction timeout). The web
  console showed stale navigation and the e2e product-switcher test
  flaked.
- **Why:** after any commit the metastore sent HIGHER_CONSISTENCY on every
  check of every account for its 10 s freshness window, even when the
  commit wrote no tuples. That skips OpenFGA's caches, and an uncached
  check that needs `metastore#acting` walks every attached workspace
  (R-15), so each list paid one walk per row (25 at a time hit OpenFGA's
  3 s deadline). Lists share one process-wide permit, so `/me` queued
  behind them, holding its database transaction open.
- **Fix:** `lake_kernel::application::freshness` scopes the window: only
  commits that applied tuples count, per account, and only checks those
  tuples can reach read fresh (scopes derived from the model and guarded by
  `crates/metastore/tests/freshness_scopes.rs`). Calls from a workspace
  just created refresh `metastore#acting` once without caches, then read
  cached. `/me` closes its transaction before its checks. The lasting fix
  is R-15 (a model change, needs an ADR).
- **Rule:** none.
