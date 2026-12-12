import { WORKSPACE_HEADER } from "@/lib/session/dev-token";
import { fetchAllPages, http, unwrap } from "../client";
import type { CreateMart, DataToken, Mart } from "../types";

// Serving: marts of the calling workspace and data tokens for the query
// gateway. The query itself goes to the gateway (src/lib/gateway).

export function listMarts(): Promise<Mart[]> {
  return fetchAllPages(async (page_token) => {
    const data = unwrap(await http().GET("/1.0/lake/serving/marts", { params: { query: { page_token } } }));
    return { items: data.marts, next: data.next_page_token };
  });
}

export async function createMart(body: CreateMart): Promise<Mart> {
  return unwrap(await http().POST("/1.0/lake/serving/marts", { body }));
}

export async function refreshMart(id: string): Promise<Mart> {
  return unwrap(await http().POST("/1.0/lake/serving/marts/{id}/refresh", { params: { path: { id } } }));
}

/**
 * A data token bound to the caller and the calling workspace: the route's,
 * or `workspaceName` for calls made outside the workspace console (the
 * account console storing a connection's secrets in one workspace's data plane).
 */
export async function createDataToken(workspaceName?: string): Promise<DataToken> {
  const init = workspaceName ? { headers: { [WORKSPACE_HEADER]: workspaceName } } : {};
  return unwrap(await http().POST("/1.0/lake/data-tokens", { body: {}, ...init }));
}
