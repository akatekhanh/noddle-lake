---
title: MCP servers
description: Give external AI clients the platform's SQL functions, vector indexes, read-only SQL and Q&A spaces as Model Context Protocol tools, each call run with the caller's own token and grants.
---

The workspace's AI gateway serves **managed MCP servers**: Model Context Protocol endpoints that let an external AI client - a coding assistant, a desktop chat app, your own agent - use the platform's functions, vector indexes, SQL and Q&A spaces as tools. Every request acts for the bearer's own principal; there is no shared service identity, and a tool runs with exactly the caller's grants.

## Scopes

Each scope is its own server URL under the AI gateway, `http://localhost:8487/api/1.0/ai/mcp/...` on a local stack:

| Scope | Path | Tools | The caller needs |
| --- | --- | --- | --- |
| Functions | `/functions/{catalog}/{schema}` | Each SQL function of the schema, named after it, described by its comment, with an input schema from its typed parameters | `EXECUTE` on the function, `CAN_USE` on a SQL warehouse and `SELECT` on what its body reads |
| Vector search | `/vector-search/{catalog}/{schema}` | Each vector index of the schema, as a similarity search (`query_text` or `query_vector`, `num_results`, `columns`, `filters`) | `SELECT` on the index |
| SQL | `/sql` | `execute_sql` - one read-only statement | `CAN_USE` on a SQL warehouse and `SELECT` on the tables; writes are refused |
| Q&A space | `/qa-spaces/{space_id}` | `ask` - a question to the space, answered with SQL, an explanation and the Trusted mark | `CAN_RUN` on the space and `CAN_QUERY` on its endpoint |

`tools/list` holds only the tools the caller may run, read through the catalog and control plane as the caller. The SQL server lists `execute_sql` only when the caller has a usable warehouse.

Optional query parameters:

- `warehouse_id` - the SQL warehouse functions and SQL run on (functions and SQL scopes); default a running warehouse the caller may use.
- `endpoint` - a serving endpoint that **governs** the server's tool calls (see below).

## Get the configuration in the console

**MCP servers** in the workspace console (AI product) lets you pick a scope, its catalog and schema or Q&A space, and an optional governing endpoint. It shows:

- the server URL, with a copy button;
- a generic client configuration to paste into your client;
- where to get a token;
- a live tools preview: `tools/list` as you, so you see what your client will get.

A generic configuration for clients that take an `mcpServers` map with Streamable HTTP servers:

```json
{
  "mcpServers": {
    "lake-functions-main-sales": {
      "type": "http",
      "url": "http://localhost:8487/api/1.0/ai/mcp/functions/main/sales",
      "headers": { "Authorization": "Bearer <your-personal-access-token>" }
    }
  }
}
```

## Tokens

The server acts as whoever the token belongs to. Use one of:

- a **personal access token** - create one under **Settings, Tokens** in the workspace (needs `CAN_USE` on the workspace's tokens object);
- an **OAuth token** of a service principal (client credentials) for unattended agents;
- a platform token or a short-lived data token.

The gateway exchanges anything but a data token for a data token of the same principal and workspace, and caches it until a minute before it expires. Only tokens reach the control plane - never a tool's arguments or results. Treat the token as a password; a client with your token can do anything your grants allow through these tools.

## What a call does

- **Functions.** The gateway checks `EXECUTE`, then runs the function's SQL body on a SQL warehouse through the query gateway as the caller. Arguments travel as typed statement parameters, never spliced into SQL text. Row filters and column masks apply.
- **Vector search** queries the index as the caller.
- **SQL** runs one read-only statement as the caller. Results are capped at 1,000 rows by default and 512 KiB of JSON.
- **Q&A space** asks the space as the caller and returns the answer's SQL - it is never run by the gateway. Run it with the SQL server's `execute_sql`.

A refusal for a missing privilege is a JSON-RPC error (code `-31003`) whose `data.privilege` names it, and nothing runs. A tool's own failure is a result marked `isError`.

## Governing endpoint

Add `?endpoint=<serving endpoint>` to a server URL to put its tool calls under an endpoint's controls:

- the caller needs `CAN_QUERY` on the endpoint;
- its rate limits apply (429 with `Retry-After`);
- its guardrails check arguments and mask results;
- usage is counted with the tool as the served entity (`mcp:<scope>/<tool>`);
- its inference table records each call's arguments and a result summary (columns and counts, never row values), and its traces table a span per call.

Independently, every request counts against the gateway's own per-caller MCP rate (120 a minute by default). An operator may require a governing endpoint on every server.

## Protocol

The servers speak MCP over Streamable HTTP, JSON-RPC 2.0: the current protocol revision (stateless, per-request `_meta`, `server/discover`, MCP headers checked against the body) and the earlier handshake revisions (`initialize`, no session id). Methods: `initialize`, `server/discover`, `ping`, `tools/list`, `tools/call`. Each `POST` carries one request or notification (a notification gets 202); batches are refused, and `GET` and `DELETE` answer 405 (no server-initiated stream). A request without a token is 401; one from a browser origin outside the gateway's allowlist is 403.

```sh
curl -s -X POST 'http://localhost:8487/api/1.0/ai/mcp/sql' \
  -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -H 'Accept: application/json, text/event-stream' \
  -d '{"jsonrpc": "2.0", "id": 1, "method": "tools/list"}'
```

## Where data lives

The MCP servers are part of the AI gateway in the workspace's data plane - yours in hybrid and BYOC. Tool arguments and results pass only between the client and that gateway (and the query gateway for SQL). The control plane is asked only for tokens, sessions and listings.

## Next steps

- [Volumes, functions and models](/guides/governance/volumes-functions-and-models/) - create the SQL functions a functions server exposes.
- [Vector search](/guides/ai/vector-search/) - build indexes for the vector search scope.
- [Q&A spaces](/guides/ai/q-a-spaces/) - curate the spaces a client can ask.
