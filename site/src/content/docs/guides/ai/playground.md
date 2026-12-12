---
title: Playground
description: Chat with a serving endpoint through the AI gateway, with a system prompt, temperature and max tokens; conversations stay in your browser.
---

The **Playground** is a place to try prompts against a serving endpoint before wiring it into an application.

:::note[Status]
The playground is built in the web console against the phase-10 contract; it answers once the AI gateway ships.
:::

## Use it

1. Pick an **endpoint**. The list holds endpoints with a chat task that you hold `CAN_QUERY` on.
2. Optionally set a **system prompt**, the **temperature** (0 to 2) and **max tokens**.
3. Type a message and press Enter (Shift+Enter adds a line). The answer streams in as the model writes it; **Stop** ends it early.

Each answer shows its token counts when the gateway returns them. Follow-up messages send the whole conversation, so the model sees the context.

## Where the conversation goes

The playground calls the [AI gateway](/guides/ai/ai-gateway/) in the workspace's data plane directly from your browser, as you, with a short-lived data token. The gateway's rate limits and guardrails apply.

The conversation is kept only in the page's memory. It is not saved to the server, to browser storage or anywhere else; **Clear**, a reload or leaving the page drops it. When the endpoint has payload logging on, the gateway writes the requests to `system.ai.gateway_requests` in the workspace's own lake, as for any caller.
