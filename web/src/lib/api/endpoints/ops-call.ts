import { ACCOUNT_LEVEL, WORKSPACE_HEADER } from "@/lib/session/dev-token";
import { routeWorkspace } from "../client";
import { ApiError } from "../errors";

// Phase 11 (platform operations) is drafted in .local/tasks/pl1-openapi-draft.yaml
// and not yet merged into contracts/openapi.yaml, so the typed client has no
// paths for it. This one helper calls those operations until the merge; then
// they move to http() and the types below to ../types.

type Query = Record<string, string | number | null | undefined>;

export type OpsInit = { body?: unknown; query?: Query; accountLevel?: boolean };

export async function opsCall<T>(method: "GET" | "POST" | "PATCH" | "PUT" | "DELETE", path: string, init: OpsInit = {}): Promise<T> {
  const origin = typeof window === "undefined" ? "http://localhost" : window.location.origin;
  const url = new URL(`/api${path}`, origin);
  for (const [key, value] of Object.entries(init.query ?? {})) {
    if (value !== null && value !== undefined && value !== "") url.searchParams.set(key, String(value));
  }
  const workspace = init.accountLevel || typeof window === "undefined" ? null : routeWorkspace(window.location.pathname);
  const headers: Record<string, string> = { [WORKSPACE_HEADER]: workspace ?? ACCOUNT_LEVEL };
  if (init.body !== undefined) headers["content-type"] = "application/json";
  const response = await fetch(url, { method, headers, body: init.body === undefined ? undefined : JSON.stringify(init.body) });
  const text = await response.text();
  let data: unknown;
  try {
    data = text ? JSON.parse(text) : undefined;
  } catch {
    data = undefined;
  }
  if (!response.ok) throw new ApiError(response.status, data);
  return data as T;
}
