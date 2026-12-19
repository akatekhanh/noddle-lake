---
title: SQL assistant
description: Generate, explain, fix and optimize SQL in the SQL editor with a model grounded only in metadata you may browse. The assistant never runs SQL.
---

The **SQL assistant** is a side panel in the [SQL editor](/guides/data-warehousing/sql-editor/). It writes a statement from a question, explains or optimizes one, fixes one from its error, or completes the text at the cursor. It reads only catalog metadata you may browse and never runs SQL: a proposed statement reaches the editor only when you click, and runs only when you run it.

## Open it

- **Assistant** in the editor toolbar, or `Cmd+I` (`Ctrl+I` elsewhere), toggles the panel.
- **Explain** on a selection explains the selected SQL, or the whole editor without a selection.
- **Fix with assistant** on a failed statement sends the statement and its error.

The panel is disabled with the reason when the workspace has no AI product, no chat default endpoint, or you lack `CAN_QUERY` on the endpoint.

## Modes

| Mode | Sends | Returns |
| --- | --- | --- |
| `chat` | Your question and the conversation so far | An answer, with SQL when it has some |
| `generate` | Your question | A statement and an explanation |
| `explain` | The statement | An explanation |
| `fix` | The statement and its error message | A corrected statement |
| `optimize` | The statement | A rewritten statement and why |
| `complete` | The editor's text and the cursor position | The text to insert at the cursor |

## Use an answer

An answer shows its SQL and the tables it reads. Choose **Insert** to put it at the cursor, **Replace selection** to replace the selected text, or **Replace all** to replace the editor's SQL; a replace shows a diff preview first. Nothing runs until you press Run.

## What the model sees

The prompt is grounded in the tables, views and metric views of your editor's default catalog and schema and any tables you name, read through the catalog **as you**:

- Names, types and comments of tables and views, and the dimensions and measures of metric views, for objects you hold `READ METADATA` on.
- Never a row value, a property or a storage location.
- Never an object you may not browse: the catalog answers `NOT_FOUND` for it, and the assistant does not name it.

The answer's first event says which tables were used and whether grounding was `ok`, `partial` (a catalog read failed) or `unavailable` (the answer is ungrounded).

## Who can use it

The assistant calls the endpoint you pick, else the workspace's chat default (set by a workspace admin under **Settings, AI functions**; see [AI functions](/guides/ai/ai-functions/#defaults-and-permissions)). You need `CAN_QUERY` on that endpoint. Its rate limits, guardrails, usage tracking and inference table apply as on any [AI gateway](/guides/ai/ai-gateway/) call.

| Refusal | When |
| --- | --- |
| `PERMISSION_DENIED` | No `CAN_QUERY` on the endpoint |
| `FAILED_PRECONDITION` | No endpoint named and no workspace chat default |
| `RESOURCE_EXHAUSTED` (429, with `Retry-After`) | A rate limit of the endpoint |

Each is answered before any catalog read or model call.

## Through the API

The assistant is an operation of the workspace's AI gateway. Get a data token (`POST /api/1.0/lake/data-tokens`; the answer's `ai_gateway_url` is the gateway), then:

```sh
curl -sN -X POST http://localhost:8487/api/1.0/ai/assistant/chat \
  -H "Authorization: Bearer $DATA_TOKEN" -H 'Content-Type: application/json' \
  -d '{"mode": "fix",
       "sql": "SELECT region, sum(amount) FROM orders",
       "error_message": "column \"region\" must appear in the GROUP BY clause",
       "context": {"catalog": "main", "schema": "sales"}}'
```

The answer is a `text/event-stream`: one `context` event (`endpoint`, `grounded`, `grounding`), `delta` events with text, then `done` with `sql`, `explanation` and `tables_used`, or `error`. `chat` and `generate` take `question`; `complete` takes `cursor` (an offset in UTF-16 code units); `endpoint` picks another chat endpoint; `history` carries earlier chat turns.

## Where data lives

The assistant runs in the AI gateway of the workspace's data plane. The prompt is built there from the gateway's own templates. Prompts, answers and the conversation never reach the control plane, which sees only usage counts. The conversation is kept by your browser and sent with each chat request; closing the tab ends it.

## Next steps

- [SQL editor](/guides/data-warehousing/sql-editor/) - running statements and the schema browser.
- [Metric views](/guides/data-warehousing/metric-views/) - measures the assistant can use with `MEASURE()`.
- [AI gateway](/guides/ai/ai-gateway/) - limits and inference tables for assistant calls.
