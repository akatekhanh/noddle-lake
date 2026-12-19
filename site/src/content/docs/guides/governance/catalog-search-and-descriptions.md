---
title: Catalog search and descriptions
description: Find catalog objects by name, column or comment with results trimmed to what you may browse, and draft table and column descriptions with a model you can query.
---

**Catalog search** finds catalogs, schemas, tables, views, volumes, functions, registered models, serving endpoints and vector indexes by name, column name and comment. It returns only what you may browse. **Draft descriptions** proposes table and column comments from the table's metadata; nothing is saved until you accept it.

Both use catalog metadata only (M1). No row value is searched, and the control plane never sees a drafting prompt or its answer.

## Search in the console

Press `Cmd+K` (`Ctrl+K` elsewhere) in the workspace console. As you type, the command palette shows an **Objects** section with the best matches, each with its object icon and the **Browse only** cue where it applies. **See all results** opens the search page (`/w/<workspace>/search`), which adds type facets with counts.

### How words match

- Every word must match. A query holds at most 8 words.
- A word with a dot (`sales.orders`) matches full names.
- Any other word matches the object's own name, one of its column names, or its comment.

Results are ranked: exact name or full name, then name prefix, then a word of the name starting with the query, then any part of the name, then a column name, then the comment. Within a rank, shorter full names come first. A result that matched on columns lists up to five of them.

Search is keyword only; there is no semantic mode yet.

### What you see

Each type is trimmed with its own listing rule, in one batch check per type and request:

| Type | You need |
| --- | --- |
| Catalog | `BROWSE` |
| Schema, table, view, volume, function, registered model | `READ METADATA` |
| Serving endpoint | `CAN_VIEW` |
| Vector index | `SELECT` |

An object you may not browse is never returned and never counted in a facet. An object you see through `BROWSE` only comes back with `browse_only: true`, and the console mutes it (see [access cues](/get-started/sign-in-and-access-cues/#access-cues-in-the-console)).

### Through the API

```sh
curl -s 'http://localhost:8480/api/1.0/lake/search?q=orders%20amount&types=table,view&max_results=20' \
  -H "Authorization: Bearer $TOKEN"
```

The answer has `results` (each with `type`, `name`, `full_name`, `match`, `matched_columns`, `browse_only`, and `comment`, `owner`, `table_type` where they apply), `facets` (visible matches per type, whatever `types` asks for) and `truncated`, which is true when a type had more candidates than were examined - refine the query.

## Draft descriptions

On a table page in **Catalog**, **Draft descriptions** asks a model for a table comment and a comment per column.

1. Pick a serving endpoint you hold `CAN_QUERY` on.
2. Optionally tick **sample values**. This needs `SELECT` on the table; a few values are read by your own warehouse statement, so row filters and column masks apply.
3. Review the answer, shown as a diff per column, and accept the comments you want.

Accepting saves through `updateTable`, which needs `MODIFY` on the table (its owner holds it), as one commit. Without `MODIFY` the action is disabled with the reason, and nothing is written.

### Where the prompt goes

The browser builds the prompt from the table's names, types and existing comments, plus the ticked sample values, and sends it to the AI gateway of the workspace's data plane with a data token. The endpoint's rate limits, guardrails, usage tracking and inference table apply as for any call. In hybrid and BYOC the prompt and the answer stay in your account; the control plane receives only the accepted comments.

## Next steps

- [Catalog model](/guides/governance/catalog-model/) - the objects search covers.
- [Privileges and ownership](/guides/governance/privileges-and-ownership/) - `BROWSE`, `READ METADATA` and `MODIFY`.
- [AI gateway](/guides/ai/ai-gateway/) - what governs the drafting call.
