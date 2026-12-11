import { createDataToken } from "@/lib/api/endpoints/serving";
import type { DataToken } from "@/lib/api/types";

// Data tokens for the query gateway (AC-SERVE-01). They live only in this
// module's memory - never in storage, cookies or the query cache - and are
// reused until shortly before they expire. Concurrent callers share one
// request. A token is bound to the caller and the calling workspace, so the
// cache is keyed by workspace; signing in as someone else reloads the page,
// which drops the module state.
export const RENEW_BEFORE_MS = 60_000;

const cache = new Map<string, DataToken>();
const inflight = new Map<string, Promise<DataToken>>();

function fresh(token: DataToken | undefined, now: number): token is DataToken {
  return token !== undefined && token.expires_at - now > RENEW_BEFORE_MS;
}

/** A usable data token for `workspace`, minting one when needed. */
export async function dataTokenFor(workspace: string, now: () => number = Date.now): Promise<DataToken> {
  const cached = cache.get(workspace);
  if (fresh(cached, now())) return cached;
  const pending = inflight.get(workspace);
  if (pending) return pending;
  const request = createDataToken()
    .then((token) => {
      cache.set(workspace, token);
      return token;
    })
    .finally(() => inflight.delete(workspace));
  inflight.set(workspace, request);
  return request;
}

/** Drops the cached token (e.g. after the gateway answered 401). */
export function forgetDataToken(workspace: string): void {
  cache.delete(workspace);
}

/** Test hook: forget every token. */
export function clearDataTokens(): void {
  cache.clear();
  inflight.clear();
}
