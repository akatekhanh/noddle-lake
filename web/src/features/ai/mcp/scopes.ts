// The managed MCP servers' URLs and a generic client configuration
// (business-spec ai.mcp, openapi mcpFunctions / mcpVectorSearch / mcpSql /
// mcpQaSpace). Pure: the page picks a scope, this builds what to copy.

export type McpScope = "functions" | "vector-search" | "sql" | "qa-spaces";

export type ServerChoice = {
  scope: McpScope;
  catalog?: string;
  schema?: string;
  spaceId?: string;
  /** The serving endpoint that governs tool calls (rate limits, guardrails, usage, inference table). */
  endpoint?: string;
};

export const SCOPES: { value: McpScope; label: string; tools: string; needs: string }[] = [
  {
    value: "functions",
    label: "Functions",
    tools: "Each SQL function of one schema, as a tool named after it.",
    needs: "EXECUTE on the function, CAN_USE on a SQL warehouse and SELECT on what it reads.",
  },
  {
    value: "vector-search",
    label: "Vector search",
    tools: "Each vector index of one schema, as a similarity search.",
    needs: "SELECT on the index.",
  },
  { value: "sql", label: "SQL", tools: "execute_sql - one read-only statement on a SQL warehouse, rows capped.", needs: "CAN_USE on a SQL warehouse and SELECT on the tables." },
  {
    value: "qa-spaces",
    label: "Q&A space",
    tools: "ask - a question to one Q&A space, answered with SQL and an explanation.",
    needs: "CAN_RUN on the space and CAN_QUERY on its chat endpoint.",
  },
];

/** The token placeholder of every snippet; the console never shows a real token. */
export const TOKEN_PLACEHOLDER = "<your-personal-access-token>";

/** The server's path under /api/1.0/ai/mcp, or null until the scope is complete. */
export function serverPath(choice: ServerChoice): string | null {
  const seg = encodeURIComponent;
  switch (choice.scope) {
    case "functions":
    case "vector-search":
      return choice.catalog && choice.schema ? `/${choice.scope}/${seg(choice.catalog)}/${seg(choice.schema)}` : null;
    case "sql":
      return "/sql";
    case "qa-spaces":
      return choice.spaceId ? `/qa-spaces/${seg(choice.spaceId)}` : null;
  }
}

/** The full server URL an MCP client is given (with the governing endpoint, if any). */
export function serverUrl(gatewayBase: string, choice: ServerChoice): string | null {
  const path = serverPath(choice);
  if (!path) return null;
  const query = choice.endpoint ? `?endpoint=${encodeURIComponent(choice.endpoint)}` : "";
  return `${gatewayBase.replace(/\/+$/, "")}/api/1.0/ai/mcp${path}${query}`;
}

/** A short server name for client configurations (`lake-functions-main-sales`). */
export function serverName(choice: ServerChoice): string {
  const parts = ["lake", choice.scope === "vector-search" ? "vectors" : choice.scope === "qa-spaces" ? "qa" : choice.scope];
  if (choice.scope === "functions" || choice.scope === "vector-search") parts.push(choice.catalog ?? "", choice.schema ?? "");
  if (choice.scope === "qa-spaces") parts.push((choice.spaceId ?? "").slice(0, 8));
  return parts
    .filter(Boolean)
    .join("-")
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, "_");
}

/** A generic MCP client configuration (Streamable HTTP with a bearer token). */
export function clientConfig(name: string, url: string): string {
  const config = { mcpServers: { [name]: { type: "http", url, headers: { Authorization: `Bearer ${TOKEN_PLACEHOLDER}` } } } };
  return JSON.stringify(config, null, 2);
}
