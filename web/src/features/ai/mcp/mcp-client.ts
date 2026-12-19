import { AiGatewayUnreachableError, aiGatewayBaseUrl } from "@/lib/gateway/ai-gateway";
import { dataTokenFor, forgetDataToken } from "@/lib/gateway/data-token";

// tools/list of a managed MCP server as the signed-in user: the browser
// posts JSON-RPC straight to the AI gateway of the workspace's data plane
// with a data token (handshake-era request: no MCP headers, so the CORS
// preflight needs only Authorization and Content-Type).

export type McpParameter = { type?: string; description?: string; format?: string; enum?: unknown[] };

export type McpTool = {
  name: string;
  title?: string;
  description?: string;
  inputSchema?: { properties?: Record<string, McpParameter>; required?: string[] };
  annotations?: { readOnlyHint?: boolean };
};

/** A JSON-RPC error of the server; data.privilege names a refused privilege. */
export class McpRpcError extends Error {
  readonly code: number;
  readonly errorCode?: string;
  readonly privilege?: string;
  constructor(code: number, message: string, data?: { error_code?: string; privilege?: string }) {
    super(message);
    this.name = "McpRpcError";
    this.code = code;
    this.errorCode = data?.error_code;
    this.privilege = data?.privilege;
  }
}

type RpcBody = {
  result?: { tools?: McpTool[] };
  error?: { code: number; message: string; data?: { error_code?: string; privilege?: string } };
};

async function post(workspace: string, path: string): Promise<Response> {
  const token = await dataTokenFor(workspace);
  const base = aiGatewayBaseUrl(token.ai_gateway_url);
  try {
    return await fetch(`${base}/api/1.0/ai/mcp${path}`, {
      method: "POST",
      headers: { authorization: `Bearer ${token.token}`, "content-type": "application/json", accept: "application/json, text/event-stream" },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/list", params: {} }),
    });
  } catch {
    throw new AiGatewayUnreachableError(base);
  }
}

/** The tools `path` (`/functions/main/sales`, `/sql` ...) lists for the caller. */
export async function listMcpTools(workspace: string, path: string): Promise<McpTool[]> {
  let response = await post(workspace, path);
  if (response.status === 401) {
    forgetDataToken(workspace);
    response = await post(workspace, path);
  }
  let body: RpcBody;
  try {
    body = (await response.json()) as RpcBody;
  } catch {
    throw new McpRpcError(-32603, `The MCP server answered ${response.status} without a JSON-RPC body.`);
  }
  if (body.error) throw new McpRpcError(body.error.code, body.error.message, body.error.data);
  return body.result?.tools ?? [];
}
