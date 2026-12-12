import createClient, { type Client } from "openapi-fetch";
import { ACCOUNT_LEVEL, WORKSPACE_HEADER } from "@/lib/session/dev-token";
import { ApiError } from "./errors";
import type { paths } from "./schema";

// The one HTTP client. It calls same-origin /api/*, which src/proxy.ts
// rewrites to the metastore with the dev token attached. Endpoint helpers in
// ./endpoints wrap it; components never call fetch directly.
//
// Calling workspace: a request made while the browser is under
// /w/<workspace>/... carries X-Lake-Workspace: <workspace> (the URL is the
// source of truth). Account-level calls pass `accountLevel` instead.
let client: Client<paths> | null = null;

/** Workspace of the current route, or null outside the workspace console. */
export function routeWorkspace(pathname: string): string | null {
  const match = /^\/w\/([^/]+)/.exec(pathname);
  if (!match?.[1]) return null;
  try {
    return decodeURIComponent(match[1]);
  } catch {
    return null;
  }
}

/** Spread into an endpoint call's init to make it account-level (no workspace suffix). */
export const accountLevel = { headers: { [WORKSPACE_HEADER]: ACCOUNT_LEVEL } } as const;

export function http(): Client<paths> {
  if (!client) {
    // Absolute base so the same code runs in the browser and in jsdom tests.
    const origin = typeof window === "undefined" ? "http://localhost" : window.location.origin;
    client = createClient<paths>({ baseUrl: `${origin}/api`, fetch: (request) => fetch(request) });
    client.use({
      onRequest({ request }) {
        if (request.headers.has(WORKSPACE_HEADER) || typeof window === "undefined") return undefined;
        const workspace = routeWorkspace(window.location.pathname);
        request.headers.set(WORKSPACE_HEADER, workspace ?? ACCOUNT_LEVEL);
        return request;
      },
    });
  }
  return client;
}

type Result<T> = { data?: T; error?: unknown; response: Response };

/** Returns the data of a successful call, or throws an ApiError. */
export function unwrap<T>(result: Result<T>): T {
  if (result.error !== undefined || !result.response.ok) {
    throw new ApiError(result.response.status, result.error);
  }
  return result.data as T;
}

/**
 * Follows next_page_token until it is absent (AC-LIST-01: a page may be empty
 * while more pages exist), and returns every item.
 */
export async function fetchAllPages<T>(
  fetchPage: (pageToken: string | undefined) => Promise<{ items: T[]; next?: string }>,
): Promise<T[]> {
  const items: T[] = [];
  let token: string | undefined;
  do {
    const page = await fetchPage(token);
    items.push(...page.items);
    token = page.next || undefined;
  } while (token);
  return items;
}

/**
 * Every resource of a SCIM list, page by page: startIndex is 1-based and the
 * server may return fewer than `count`, so stop at totalResults or an empty page.
 */
export async function fetchAllScim<T>(fetchPage: (startIndex: number) => Promise<{ Resources?: T[]; totalResults?: number }>): Promise<T[]> {
  const items: T[] = [];
  // Bounded, so a server that ignores startIndex cannot loop the console.
  for (let pages = 0; pages < 100; pages++) {
    const page = await fetchPage(items.length + 1);
    const resources = page.Resources ?? [];
    items.push(...resources);
    if (resources.length === 0 || items.length >= (page.totalResults ?? items.length)) break;
  }
  return items;
}
