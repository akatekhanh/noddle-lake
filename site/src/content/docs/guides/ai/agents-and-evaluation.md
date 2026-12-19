---
title: Agents and evaluation
description: Preview - register tool-using agents as model versions and serve them as endpoints, evaluate them with LLM judges and assertions, and let experts label their traces in the review app.
---

:::note[Preview]
Agents, evaluation and the review app are specified in the contract (phase 17) and still being built. This page describes the contract; details may change.
:::

## Agents

An **agent** is a version of a registered model with kind `agent`. Its definition - a system prompt, a chat endpoint, tools and a step limit - is registered with `POST /api/2.1/unity-catalog/models/{full_name}/agent-versions` (`CREATE MODEL VERSION` on the model). The version is ready at once and never changes; a changed agent is a new version.

| Field | Notes |
| --- | --- |
| `system_prompt` | Up to 32 KiB. |
| `chat_endpoint` | A serving endpoint of an external chat model; callers need `CAN_QUERY` on it. |
| `tools` | Up to 32: `uc_function` (`catalog.schema.function`), `vector_search` (`catalog.schema.index`), `qa_space` (space id) or `mcp` (a managed [MCP server](/guides/ai/mcp-servers/) path such as `sql` or `functions/main/sales`). |
| `max_steps` | 1 to 20 model turns per run; 8 when absent. |
| `warehouse_id`, `temperature` | Optional. |

Serve a version from a [serving endpoint](/guides/ai/serving-endpoints/) like any model version. The AI gateway runs the tool-calling loop, so nothing is hosted.

- **Runs as the caller.** The chat endpoint and every tool run with the caller's own rights. A tool the caller may not run is not offered to the model; a refused call is returned to the model as the tool's error.
- **Governed like any call.** Callers need `CAN_QUERY` on the agent endpoint; its rate limits, guardrails, usage, inference table and traces apply.
- **One trace per run.** The run's span is the root, with a child span per model turn and per tool call. Tool results are summarized there (sizes and status), not stored.

In the console, **Agents** lists agent endpoints with a test chat that shows each model turn and tool call.

## Evaluation

An **evaluation dataset** is a lake table with a `request` column and optionally `expected_response`, `expected_facts`, `guidelines` and `source_trace_id`. Register one in **Evaluation**: create it empty (`CREATE TABLE`) or register an existing table you may `SELECT`. Add rows as any writer of the table (`MODIFY`), from traces, or from the review app.

An **evaluation run** is a job, run as its creator, that calls a candidate endpoint for each row (up to 5,000; 500 by default), scores each answer and writes one row per example to `<dataset>_eval_<run>`. Creating one needs `SELECT` on the dataset, `CREATE TABLE` on its schema and `CAN_QUERY` on the candidate and judge endpoints.

| Scorers | How they decide |
| --- | --- |
| `correctness`, `groundedness`, `relevance`, `safety`, `guidelines` | LLM judges: the judge endpoint answers pass or fail with a rationale, using the gateway's own prompts. |
| `contains`, `regex`, `json_valid`, `latency`, `token_budget` | Assertions, decided without a model. |

A scorer with nothing to judge (no expected answer, no retrieved context, no guidelines) is skipped, not failed. The run reports pass, fail and skip counts per scorer, and the console's comparison matrix lines runs of one dataset up by pass rate, so two agent versions are compared on the same examples.

## Review app

In **Review app**, a subject-matter expert chats with an agent endpoint (`CAN_QUERY`) or labels its traces (`SELECT` on its traces table): thumbs up or down, a rationale and an expected answer. Labels go to the endpoint's `<prefix>_assessments` table next to its traces table, owned by the endpoint's creator; the endpoint needs an inference table. A label can also add the trace's request and the expected answer to an evaluation dataset, written as the reviewer (`MODIFY`).

## Where data lives

The control plane keeps definitions, grants, usage counts and per-scorer counts. Agent messages, tool arguments and results, dataset rows, judge prompts and rationales, and labels stay in the workspace's data plane and lake - in your account in hybrid and BYOC.

## Next steps

- [MCP servers](/guides/ai/mcp-servers/) - the tools an agent can use.
- [AI gateway](/guides/ai/ai-gateway/#traces) - traces and inference tables.
- [Quality monitors](/guides/data-engineering/quality-monitors/) - watch a served agent's inference table over time.
