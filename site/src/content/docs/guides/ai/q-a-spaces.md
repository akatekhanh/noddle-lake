---
title: Q&A spaces
description: Let people ask questions in plain language over curated tables and metric views - instructions, trusted queries, benchmarks and feedback, with every answer's SQL run as the asker.
---

A **Q&A space** answers questions in plain language over a curated set of tables, views and metric views. Curators give it instructions, **trusted queries** and **benchmarks**; askers get an answer with its SQL, a result table and a suggested chart. The model only writes SQL. Your browser runs it on the space's SQL warehouse **as you**, so every answer shows exactly the rows your own grants, row filters and column masks allow.

## Who can do what

| Level | Allows |
| --- | --- |
| `CAN_VIEW` | See the space - title, description, assets, sample questions |
| `CAN_RUN` | Also ask questions and keep your own conversations |
| `CAN_EDIT` | Also change instructions, trusted queries and benchmarks, run benchmarks and read feedback |
| `CAN_MANAGE` | Also change permissions and delete the space |
| `IS_OWNER` | The creator |

- Any workspace member with `SQL_ACCESS` or `WORKSPACE_ACCESS` can create a space and becomes its owner. Listing, viewing and asking need any access entitlement, `CONSUMER_ACCESS` included.
- Workspace admins hold `CAN_MANAGE` on every space. A caller without `CAN_VIEW` gets `NOT_FOUND`.
- Asking also needs `CAN_QUERY` on the space's chat endpoint, `CAN_USE` on its warehouse to run the answer, and `SELECT` on what the answer reads. Without `CAN_RUN`, `CAN_QUERY` or an endpoint, the question box is disabled with the reason.

No level lends the owner's access. Share a space from its **Share** action or through the permissions API with object type `qa-spaces`.

## Curate a space

In **Q&A spaces**, create a space and fill in its tabs:

| Part | Limits | Notes |
| --- | --- | --- |
| Title, description | 200 / 2,000 characters | |
| SQL warehouse | | Answers run here; you need `CAN_USE` on it to save. |
| Chat endpoint | | A chat serving endpoint; empty uses the workspace's chat default. |
| Assets | Up to 30 | Tables, views and metric views by full name. |
| Instructions | 20,000 characters | Business terms, conventions, what to prefer. |
| Trusted queries | Up to 50 | A question and its SQL, with up to 10 typed parameters (`string`, `number`, `date`) the SQL names as `:name`. |
| Sample questions | Up to 10 | Shown to askers as starting points. |
| Benchmarks | Up to 50 | A question and the SQL that answers it correctly. |

Only `CAN_EDIT` holders see instructions, trusted queries and benchmarks.

## Ask

Open the space and type a question. An answer streams in:

1. **Trusted match.** If the question closely matches a trusted query's question (same normalized words, or at least 80% word overlap), that query answers it without calling a model, and the answer is marked **Trusted**.
2. **Otherwise the model answers**, as you, grounded in the space's assets **you** may browse (names, types, comments and metric view fields - never row values), its instructions, its trusted queries as examples and the conversation's earlier turns. An asset you may not browse is left out and never named. Metric views are queried with `MEASURE()`.
3. **Your browser runs the SQL** on the space's warehouse through the query gateway as you, and shows the first rows and a suggested chart.

Every answer shows its SQL. Rate an answer up or down with an optional comment; curators read ratings on the **Feedback** tab (question, SQL, rating, comment and asker - never rows).

## Benchmarks

**Run benchmarks** (needs `CAN_EDIT`) answers every benchmark question as you, exactly as a question would be answered, then runs the generated SQL and the expected SQL as you and compares their results. A benchmark passes when both return the same columns and the same rows - values compared as text after trimming, numbers by value - in order only when the expected SQL ends with a top-level `ORDER BY`. Trusted query parameters are bound with their defaults. The pass rate is shown, not stored, so run benchmarks after each change to instructions or trusted queries.

## Through the API

The definition lives in the control plane; conversations live in the AI gateway.

| Operation | Path | Needs |
| --- | --- | --- |
| Create, list, get, replace, delete a space | `/api/1.0/lake/qa-spaces[/{id}]` (metastore) | member; `CAN_VIEW`; `CAN_EDIT`; `CAN_MANAGE` |
| Start a conversation | `POST /api/1.0/ai/qa-spaces/{space_id}/conversations` (AI gateway) | `CAN_RUN` |
| Ask | `POST .../conversations/{conversation_id}/messages` with `{"content": "..."}` | `CAN_RUN`, `CAN_QUERY` |
| Rate an answer | `POST .../messages/{message_id}/feedback` with `{"rating": "up"}` | `CAN_RUN` |
| Read feedback | `GET /api/1.0/ai/qa-spaces/{space_id}/feedback` | `CAN_EDIT` |
| Run benchmarks | `POST /api/1.0/ai/qa-spaces/{space_id}/benchmarks/run` | `CAN_EDIT` |

Calls to the AI gateway use a data token. An answer is a `text/event-stream`: `status`, `context` (grounded assets, or `trusted`), `sql` (with `trusted` and parameters), `result` (tells the client to run the SQL on the warehouse and how many rows to show), a chart hint, then `done` - or `error`. The gateway never runs the SQL; a client runs it through the query gateway with the asker's data token.

A space can also be reached by external AI clients through its [MCP server](/guides/ai/mcp-servers/).

## Where data lives

The control plane keeps the space's definition, grants and usage counts. Questions, answers, conversations and feedback are kept by the AI gateway in the workspace's data plane, readable by their asker; rows go from the query gateway to the browser only. In hybrid and BYOC none of it leaves your account.

## Next steps

- [Metric views](/guides/data-warehousing/metric-views/) - give a space shared measures to answer with.
- [SQL assistant](/guides/data-warehousing/sql-assistant/) - the same grounding inside the SQL editor.
- [AI functions](/guides/ai/ai-functions/#defaults-and-permissions) - the workspace's chat default.
