import { ApiError } from "@/lib/api/errors";
import { gatewayBaseUrl } from "./config";
import { dataTokenFor, dataTokenIn, forgetDataToken, namedTokenKey } from "./data-token";
import { GatewayUnreachableError } from "./run-query";

// Operations served by the query gateway of the workspace's data plane
// (openapi x-served-by: query_gateway, security dataToken). The browser calls
// the gateway straight with a data token (architecture.yaml web_app.zones
// data_plane); nothing here goes through the metastore proxy.

export type GatewayInit = {
  method?: "GET" | "POST" | "PUT" | "DELETE";
  body?: unknown;
  /**
   * Mint the data token in this workspace (by name) instead of the route's:
   * for calls made from the account console, which has no route workspace.
   */
  inWorkspace?: string;
};

async function send(workspace: string, path: string, init: GatewayInit): Promise<Response> {
  const token = init.inWorkspace ? await dataTokenIn(init.inWorkspace) : await dataTokenFor(workspace);
  const base = gatewayBaseUrl(token.gateway_url);
  const headers: Record<string, string> = { authorization: `Bearer ${token.token}` };
  if (init.body !== undefined) headers["content-type"] = "application/json";
  try {
    return await fetch(`${base}/api${path}`, {
      method: init.method ?? "GET",
      headers,
      body: init.body === undefined ? undefined : JSON.stringify(init.body),
    });
  } catch {
    throw new GatewayUnreachableError(base);
  }
}

async function json(response: Response): Promise<unknown> {
  if (response.status === 204) return undefined;
  try {
    return await response.json();
  } catch {
    return undefined;
  }
}

/**
 * One call to the query gateway with the workspace's data token. A 401 is
 * about the data token (expired or refused), never the console session: mint
 * a new token and retry once. Other failures become ApiError. `path` starts
 * with the contract path (`/1.0/lake/...`).
 */
export async function gatewayRequest<T>(workspace: string, path: string, init: GatewayInit = {}): Promise<T> {
  let response = await send(workspace, path, init);
  if (response.status === 401) {
    forgetDataToken(init.inWorkspace ? namedTokenKey(init.inWorkspace) : workspace);
    response = await send(workspace, path, init);
  }
  const data = await json(response);
  if (!response.ok) throw new ApiError(response.status, data);
  return data as T;
}
