---
title: AI gateway
description: The OpenAI-compatible gateway in each data plane - provider keys as catalog connections, rate limits, usage tracking, payload logging and guardrails.
---

The **AI gateway** is one OpenAI-compatible gateway per data plane (ADR-026). Every serving endpoint call, playground message, embedding and vector index query goes through it with a short-lived data token.

:::note[Status]
The AI gateway is specified in the contract (phase 10, component `ai_gateway`) and the web console's **AI gateway** area is built against it. It listens on port 8487 in the local stack once the phase-10 backend ships.
:::

## Bring your own key

Provider keys live only in catalog connections of type `OPENAI_COMPATIBLE`. An account admin creates the connection (name, base URL, key) under **Account, Catalog**; the key is stored as a secret option in the data plane and is never returned, logged or sent to the control plane (`AC-AI-02`). Serving an external model through a connection needs `USE CONNECTION` on it.

## Settings per endpoint

Set on an endpoint's **Gateway** tab with `CAN_MANAGE`:

| Setting | What it does |
| --- | --- |
| Rate limits | Calls and tokens a minute, for the whole endpoint and for each caller. Past a limit the gateway answers `RESOURCE_EXHAUSTED`. Empty means no limit. |
| Usage tracking | Records caller, endpoint, input and output tokens, latency and status per request. These counts are M1 and reach the control plane for the Usage tab and system tables. |
| Payload logging | Writes prompts and answers to `system.ai.gateway_requests` in the workspace's own lake only - never to the control plane. Off by default. |
| Blocked keywords | A list of words or phrases; a request or answer containing one is refused with `PERMISSION_DENIED` naming the guardrail. |
| PII | Off, block requests and answers that contain personal data, or mask it before it reaches the model and the caller. |

## The overview page

The workspace console's **AI gateway** area shows every endpoint you can see with its limits, guardrails and logging, the last 24 hours of requests, tokens and errors, and the provider connections you can see. Each endpoint links to its Gateway tab.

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
