---
title: AI gateway
description: The OpenAI-compatible gateway in each data plane - provider keys as catalog connections, rate limits, traffic split and fallback, guardrails, usage, inference tables and traces.
---

The **AI gateway** is one OpenAI-compatible gateway per data plane (ADR-026). Every serving endpoint call, playground message, embedding, vector index query, AI function, SQL assistant request, Q&A space answer and MCP tool call goes through it with a short-lived data token, as the caller.

:::note[Status]
Built (phase 10; rate limits per user, group and service principal, traffic split, fallback, inference tables and traces in phase 13). It listens on port 8487 in the local stack.
:::

## Bring your own key

Provider keys live only in catalog connections of type `OPENAI_COMPATIBLE`. An account admin creates the connection (name, base URL, key) under **Account, Catalog**; the key is stored as a secret option in the data plane and is never returned, logged or sent to the control plane (`AC-AI-02`). Serving an external model through a connection needs `USE CONNECTION` on it.

## Settings per endpoint

An endpoint's page in **Model serving** has these gateway tabs. Everyone with `CAN_VIEW` sees them; only `CAN_MANAGE` holders edit them.

| Tab | Settings |
| --- | --- |
| **Traffic & fallback** | Served entities, the traffic split and the fallback order. |
| **Rate limits & guardrails** | Rate limits, usage tracking, payload logging, blocked keywords and PII handling. |
| **Inference table** | Where request payloads and traces are written. |
| **Traces** | Recent traces as a span waterfall. |

### Rate limits

A rate limit allows a number of calls, tokens, or both, per minute. Its **key** decides who shares the budget:

| Key | Bucket |
| --- | --- |
| `endpoint` | One bucket for every caller of the endpoint. |
| `principal` | One bucket per caller. |
| `user`, `service_principal` | The named principal's own bucket, which replaces its per-caller bucket. Use it to give one caller more or less. |
| `group` | One bucket shared by all members of the named group. |

A call is admitted only when every limit that applies has room; a refused call takes nothing from any bucket. Past a limit the gateway answers **429 `RESOURCE_EXHAUSTED`** with a `Retry-After` header. Limits are kept in each gateway's memory.

### Traffic split and fallback

Each served entity gets a whole-number percentage, summing to 100, and each call picks an entity by weight. The **fallback** list (up to 10 served entities, in order) is tried when the picked entity answers 429 or 5xx or cannot be reached. The entity that answered is named in the `x-lake-served-entity` response header and in usage, so a 30/70 split with a fallback shows exactly which model served each call.

### Guardrails, usage and payload logging

| Setting | What it does |
| --- | --- |
| Usage tracking | Records caller, endpoint, served entity, input and output tokens, latency and status per request. These counts are M1 and reach the control plane for the **Usage** tab and system tables. |
| Payload logging | Writes prompts and answers to `system.ai.gateway_requests` in the workspace's own lake - never to the control plane. Off by default. |
| Blocked keywords | A request or answer containing one is refused with `PERMISSION_DENIED` naming the guardrail. |
| PII | `none`, `block` requests and answers that contain personal data, or `mask` it before it reaches the model and the caller. |

## Inference tables

An inference table records every request an endpoint serves as rows in your lake. Enable it on the **Inference table** tab with a catalog, a schema and a table prefix. It creates two catalog tables:

- **`<prefix>_payload`** - one row per request: request and response payloads (each capped at 1 MiB, with a truncation flag), tokens, latency, status, guardrail outcome, principal, served entity and time.
- **`<prefix>_traces`** - OpenTelemetry spans (see [Traces](#traces)).

Rules:

- Enabling needs `CREATE TABLE` on the schema, checked as you. The tables are owned by the endpoint's **creator**, and anyone reads them with `SELECT`, granted like any table.
- The AI gateway writes the rows in batches, in the data plane; a row appears within seconds. Nothing of them reaches the control plane.
- Disabling stops the writes; the tables stay.
- They make good input for a [quality monitor](/guides/data-engineering/quality-monitors/) in `inference_log` mode.

```sql
SELECT served_entity, status, count(*) AS calls,
       avg(latency_ms) AS avg_ms, sum(input_tokens + output_tokens) AS tokens
FROM main.ml.support_bot_payload
WHERE event_time >= now() - INTERVAL 1 DAY
GROUP BY ALL;
```

The payload table's columns are `request_id`, `event_time`, `endpoint`, `served_entity`, `fallback_from`, `principal`, `status`, `status_code`, `input_tokens`, `output_tokens`, `latency_ms`, `guardrail`, `request`, `response`, `truncated` and `trace_id`.

## Traces

The gateway records one span for every request it serves. Your application can add its own spans - retrieval, tool calls, post-processing - by exporting them over **OTLP/HTTP JSON** to the endpoint:

```sh
curl -s -X POST http://localhost:8487/api/1.0/ai/serving-endpoints/support-bot/traces \
  -H "Authorization: Bearer $DATA_TOKEN" -H 'Content-Type: application/json' \
  -d @spans.json   # an OpenTelemetry ExportTraceServiceRequest
```

- Use any OpenTelemetry exporter configured for HTTP with JSON encoding; protobuf is refused. Spans following the `gen_ai.*` semantic conventions show their model and token attributes.
- Sending needs `CAN_QUERY` on the endpoint and an enabled inference table (`FAILED_PRECONDITION` otherwise). Spans past the per-request cap are counted in `partialSuccess`.
- Spans land in `<prefix>_traces` and appear on the **Traces** tab within about a minute: a list of recent traces (filter by time, errors only) and a waterfall per trace, with each span's source (`gateway` or `client`).
- Reading traces needs `SELECT` on the traces table; the gateway reads it through the catalog as you. `GET /api/1.0/ai/serving-endpoints/{name}/traces` and `.../traces/{trace_id}` return the same data.

## The overview page

The workspace console's **AI gateway** area shows every endpoint you can see with its limits, guardrails and logging, the last 24 hours of requests, tokens and errors, and the provider connections you can see. Each endpoint links to its tabs.

## Call it from code

OpenAI SDKs work by changing the base URL; the model is the serving endpoint's name:

```python
from openai import OpenAI

client = OpenAI(base_url="http://localhost:8487/api/1.0/ai/v1", api_key="<your-token>")
answer = client.chat.completions.create(
    model="support-bot",  # the serving endpoint's name
    messages=[{"role": "user", "content": "Hello"}],
)
print(answer.choices[0].message.content)
```

Use a token issued to you or to a service principal, never a provider key. Calls need `CAN_QUERY` on the endpoint and count against its rate limits. `POST /api/1.0/ai/v1/embeddings` and `POST /api/1.0/ai/serving-endpoints/{name}/invocations` are served the same way.

In the browser, the console sets the gateway's address with `NEXT_PUBLIC_LAKE_AI_GATEWAY_URL` (default `http://localhost:8487`).

## Where data lives

The gateway runs in the workspace's data plane: ours in SaaS, yours in hybrid and BYOC. Prompts, completions, payloads and traces stay there and in your lake. The control plane keeps endpoint configuration and usage counts only.

## Next steps

- [Serving endpoints](/guides/ai/serving-endpoints/) - served entities and endpoint permissions.
- [AI functions](/guides/ai/ai-functions/) - call endpoints from SQL.
- [MCP servers](/guides/ai/mcp-servers/) - govern tool calls with an endpoint's limits and tables.
