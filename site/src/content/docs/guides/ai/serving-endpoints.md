---
title: Serving endpoints
description: Serve a registered model version or an external provider model behind one named endpoint, split traffic, scale to zero, and control who may call it.
---

A **serving endpoint** answers model calls for the AI product (`CAP-AI`). It serves one or more **served entities** and splits traffic between them. Every call to an endpoint goes through the [AI gateway](/guides/ai/ai-gateway/) in the workspace's data plane.

:::note[Status]
Serving endpoints are specified in the contract (phase 10) and built in the web console's **Model serving** area; the server answers them once the phase-10 backend ships. The operations are listed under [Planned operations](/reference/generated/rest-api/#planned-operations).
:::

## Served entities

| Kind | What it serves | Runs on |
| --- | --- | --- |
| Model version | A version, or an alias such as `@champion`, of a registered model in the catalog | A serving compute in the workspace's data plane (Small, Medium or Large) |
| External model | A model behind an `OPENAI_COMPATIBLE` catalog connection, with the provider's model name and a task (chat, completions or embeddings) | The provider; the gateway calls it from the data plane with the connection's key |

An alias follows whichever version it points at, so moving `@champion` on the model's catalog page changes what the endpoint serves without editing it.

## Traffic split

Each served entity gets a whole-number percentage; the shares must add up to exactly 100. A single entity takes all traffic. The console splits evenly when you add or remove an entity and refuses to save a split that does not sum to 100.

## Scale to zero

A served model version can scale to zero after it has been idle, like a compute's auto-stop. The first call after that waits for a cold start.

## Who may do what

| Level | Allows |
| --- | --- |
| `CAN_VIEW` | See the endpoint, its configuration and usage |
| `CAN_QUERY` | Also call it through the AI gateway |
| `CAN_MANAGE` | Also edit served entities, traffic and gateway settings, change permissions, delete it |

- Creating an endpoint needs `WORKSPACE_ACCESS`, `EXECUTE` on each served registered model and `USE CONNECTION` on each connection. They are checked as the creator, who is recorded on the endpoint and never changes.
- Callers need only `CAN_QUERY`: a model's `EXECUTE` is checked as the endpoint's creator, not as the caller. Editing the endpoint re-checks the creator's grants.
- Workspace admins hold `CAN_MANAGE` on every endpoint through inheritance.

## In the console

**Model serving** lists the endpoints you hold at least `CAN_VIEW` on, with state, served entities, their traffic and your level. An endpoint's page has these tabs:

- **Overview** - served entities with compute size, scale to zero and traffic; edit them with `CAN_MANAGE`.
- **Usage** - requests, tokens, errors and p95 latency over the last hour, day or week. These are counts only; prompts and answers are never part of usage.
- **Gateway** - rate limits, usage tracking, payload logging and guardrails (see [AI gateway](/guides/ai/ai-gateway/)).
- **Query** - a test box that sends one request from your browser to the gateway as you.
- **Permissions** - grant `CAN_VIEW`, `CAN_QUERY` or `CAN_MANAGE`; inherited entries show where they come from.

The **Models** area lists the registered models you can see across catalogs, with their versions and aliases, and a **Serve** action that opens the endpoint editor on a model, a version or an alias.

## Data boundary

An endpoint runs in the workspace's data plane. Prompts, completions and embeddings never reach the control plane in hybrid and BYOC (`AC-AI-03`); the control plane keeps only the configuration and usage counts.
