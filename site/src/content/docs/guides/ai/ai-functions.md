---
title: AI functions in SQL
description: Call serving endpoints from SQL on a warehouse or in a job - ai_query, the task functions (classify, extract, summarize, translate, mask, similarity), vector_search, defaults, row guard, cost and batch inference.
---

**AI functions** call [serving endpoints](/guides/ai/serving-endpoints/) from SQL. They run where the statement runs - a SQL warehouse or a job - and every call goes through the [AI gateway](/guides/ai/ai-gateway/) of the workspace's data plane, as the caller. Prompts and answers stay in the data plane; they never reach the control plane.

```sql
SELECT id,
       ai_classify(body, ['bug', 'feature', 'question']) AS kind,
       ai_summarize(body, 20)                            AS gist
FROM (SELECT id, body FROM main.support.tickets LIMIT 100);
```

:::note[Status]
AI functions are specified in the contract (phase 14, `business-spec ai.ai_functions`). SQL warehouses run them with the statement's data token. In **jobs** (workflow `sql` tasks) they need the agent to pass a data token of the run-as principal to the statement; that part is planned, so batch inference jobs are planned too (`AC-AI14-05`).
:::

## Functions

| Function | Returns | What it does |
| --- | --- | --- |
| `ai_query(endpoint VARCHAR, prompt VARCHAR [, options VARCHAR])` | `VARCHAR`; `STRUCT(response VARCHAR, error_message VARCHAR)` with `fail_on_error` false | Calls the named serving endpoint once per row. |
| `ai_gen(prompt VARCHAR)` | `VARCHAR` | Answers the prompt. |
| `ai_classify(text VARCHAR, labels)` | `VARCHAR` | One of the labels, or `NULL` when none fits. |
| `ai_extract(text VARCHAR, labels)` | `VARCHAR` | A JSON object `{label: value or null}` with one key per label. |
| `ai_summarize(text VARCHAR [, max_words INTEGER])` | `VARCHAR` | A summary of at most `max_words` words (default 50). |
| `ai_translate(text VARCHAR, to_lang VARCHAR)` | `VARCHAR` | The text in the target language: a code (`'es'`) or a name (`'French'`). |
| `ai_mask(text VARCHAR, labels)` | `VARCHAR` | The text with every entity of those kinds replaced by `[MASKED]`. |
| `ai_similarity(a VARCHAR, b VARCHAR)` | `DOUBLE` | Cosine similarity of the two texts' embeddings, from -1 to 1. |
| `ai_analyze_sentiment(text VARCHAR)` | `VARCHAR` | `positive`, `negative`, `neutral` or `mixed`. |
| `ai_fix_grammar(text VARCHAR)` | `VARCHAR` | The text with grammar and spelling corrected. |
| `vector_search(index => ..., query_text => ...)` | table | The nearest rows of a vector index; see [below](#vector_search). |

`labels` is a list (`['bug', 'feature']`) or a comma-separated string (`'bug,feature'`). A `NULL` input returns `NULL` without a model call.

### ai_query options

The third argument of `ai_query` is a constant JSON string:

| Option | Default | Effect |
| --- | --- | --- |
| `fail_on_error` | `true` | `false` returns `STRUCT(response, error_message)`: a failed row gets its error in `error_message` instead of failing the statement. |
| `response_format` | none | A JSON schema object; the answer is JSON text that follows it. |
| `max_tokens` | endpoint's | Most tokens in each answer. |
| `temperature` | endpoint's | Sampling temperature. |
| `max_rows` | the row guard | This statement's AI row guard, capped by the deployment's. |

```sql
SELECT id,
       ai_query('chat-prod',
                concat('Extract the order number from: ', body),
                '{"fail_on_error": false, "max_tokens": 50,
                  "response_format": {"type": "object", "properties": {"order": {"type": "string"}}}}') AS ai
FROM (SELECT id, body FROM main.support.tickets LIMIT 20);
```

## Defaults and permissions

`ai_query` names its endpoint. Every other function (a **task function**) calls the workspace's default endpoint:

1. its own override, when one is set for that function;
2. else the **embedding endpoint** (`ai_similarity`) or the **chat endpoint** (all the others);
3. else the statement fails with `FAILED_PRECONDITION` naming the function.

A workspace admin sets the defaults under **Settings, AI functions**; every member sees them there. The same settings are `GET` and `PUT /api/1.0/lake/workspaces/{id}/ai-functions` (`getAiFunctionSettings`, any member; `updateAiFunctionSettings`, `WORKSPACE_ADMIN`). Every endpoint named must be a serving endpoint of the workspace.

A default grants nothing. Whoever runs the statement needs **`CAN_QUERY`** on the endpoint each function calls; without it the statement fails with `PERMISSION_DENIED` naming the endpoint (with `fail_on_error` false, `ai_query` records it per row instead). The endpoint's rate limits, guardrails, usage tracking and payload logging apply as for any other call.

## vector_search

`vector_search` is a table function - the only one a SQL warehouse accepts. It takes named arguments, all constants:

| Argument | Default | Meaning |
| --- | --- | --- |
| `index` | required | Full name of the [vector index](/guides/ai/vector-search/), `'catalog.schema.index'`. |
| `query_text` | required | Text to search for. |
| `num_results` | 10 | Rows to return. |
| `query_type` | `'ANN'` | `'ANN'` (nearest neighbours) or `'HYBRID'` (vectors plus keywords). |
| `filters` | none | A JSON object of column values, `'{"region": "EU"}'`. |

```sql
SELECT id, body, score
FROM vector_search(index => 'main.support.tickets_idx',
                   query_text => 'refund not received',
                   num_results => 5,
                   filters => '{"status": "open"}');
```

It returns the index's key and text columns plus `score DOUBLE`. The index is read through the AI gateway as you, so rows come back only with `SELECT` on the index.

## Row guard and cost

Each row is one model call, billed by the endpoint's provider. Calls go in batches with bounded concurrency, and identical inputs in a batch are sent once.

- A **SQL warehouse** statement stops with `INVALID_PARAMETER_VALUE` before sending AI rows past its guard: **1,000** rows by default. A job allows 100,000. `max_rows` in `ai_query`'s options lowers or raises it up to the deployment's cap.
- **Put `LIMIT` in a subquery.** The engine evaluates functions on batches of up to 2,048 rows before an outer `LIMIT` applies, so `SELECT ai_gen(x) FROM t LIMIT 10` can still send a whole batch. Write `SELECT ai_gen(x) FROM (SELECT x FROM t LIMIT 10)` instead.
- The SQL editor marks a statement that calls AI functions with a **Calls AI functions** badge next to Run; hover it for these rules.

## Batch inference

To run a model over a whole table, use a job: a [workflow](/guides/data-engineering/workflows/) `sql` task whose statement writes the answers into a table. With `fail_on_error` false, a failed row does not stop the job; its error lands in `ai.error_message`:

```sql
CREATE TABLE main.s.out AS
SELECT *, ai_query('chat-prod', prompt_col, '{"fail_on_error": false}') AS ai
FROM main.s.src;
```

The write is checked as the workflow's run-as principal, who needs `CAN_QUERY` on the endpoint. Find failed rows with `SELECT * FROM main.s.out WHERE ai.error_message IS NOT NULL`.

## Errors

| Code | When |
| --- | --- |
| `PERMISSION_DENIED` | The caller lacks `CAN_QUERY` on the endpoint a function calls (the message names it), or `SELECT` on a vector index. |
| `FAILED_PRECONDITION` | A task function has no endpoint: no override and no workspace default (the message names the function). |
| `INVALID_PARAMETER_VALUE` | The statement would pass its AI row guard; bad `ai_query` options; a `vector_search` argument that is not a constant; any other table function on a SQL warehouse. |
| `NOT_FOUND` | Saving defaults that name an endpoint the workspace does not have. |
| `RESOURCE_EXHAUSTED` | The endpoint's rate limit was hit (the AI gateway's 429). |

## Next steps

- [Serving endpoints](/guides/ai/serving-endpoints/) - create the endpoints the functions call and grant `CAN_QUERY`.
- [AI gateway](/guides/ai/ai-gateway/) - rate limits, guardrails and usage for every call.
- [SQL editor](/guides/data-warehousing/sql-editor/) - completion and signature help for these functions.
