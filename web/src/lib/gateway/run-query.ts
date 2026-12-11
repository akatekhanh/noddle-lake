import { ApiError } from "@/lib/api/errors";
import { gatewayBaseUrl } from "./config";
import { dataTokenFor, forgetDataToken } from "./data-token";

// runServingQuery, served by the query gateway (openapi x-served-by). The
// browser calls the gateway directly with a data token; rows never pass
// through the control plane (data_paths.dashboard_query).
export type QueryColumn = { name: string; type: string };
export type QueryResult = {
  columns: QueryColumn[];
  rows: unknown[][];
  row_count: number;
  truncated: boolean;
};

export const DEFAULT_MAX_ROWS = 1000;

/** The gateway could not be reached at all (down, wrong URL, or CORS refused). */
export class GatewayUnreachableError extends Error {
  readonly title = "Query gateway unreachable";
  constructor(url: string) {
    super(`No answer from ${url}. Check that the query gateway runs and lists this console's origin in LAKE_GATEWAY_ALLOWED_ORIGINS.`);
    this.name = "GatewayUnreachableError";
  }
}

async function post(workspace: string, sql: string, maxRows: number): Promise<Response> {
  const token = await dataTokenFor(workspace);
  const base = gatewayBaseUrl(token.gateway_url);
  try {
    return await fetch(`${base}/api/1.0/lake/query`, {
      method: "POST",
      headers: { authorization: `Bearer ${token.token}`, "content-type": "application/json" },
      body: JSON.stringify({ sql, max_rows: maxRows }),
    });
  } catch {
    throw new GatewayUnreachableError(base);
  }
}

async function body(response: Response): Promise<unknown> {
  try {
    return await response.json();
  } catch {
    return undefined;
  }
}

/**
 * Runs one SELECT over the workspace's marts. A 401 means the data token
 * expired or was refused: mint a new one and retry once.
 */
export async function runServingQuery(workspace: string, sql: string, maxRows = DEFAULT_MAX_ROWS): Promise<QueryResult> {
  let response = await post(workspace, sql, maxRows);
  if (response.status === 401) {
    forgetDataToken(workspace);
    response = await post(workspace, sql, maxRows);
  }
  const data = await body(response);
  if (!response.ok) throw new ApiError(response.status, data);
  return data as QueryResult;
}
