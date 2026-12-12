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

function cached(key: string, mint: () => Promise<DataToken>, now: () => number): Promise<DataToken> {
  const token = cache.get(key);
  if (fresh(token, now())) return Promise.resolve(token);
  const pending = inflight.get(key);
  if (pending) return pending;
  const request = mint()
    .then((minted) => {
      cache.set(key, minted);
      return minted;
    })
    .finally(() => inflight.delete(key));
  inflight.set(key, request);
  return request;
}

/** A usable data token for `workspace` (the route's workspace), minting one when needed. */
export function dataTokenFor(workspace: string, now: () => number = Date.now): Promise<DataToken> {
  return cached(workspace, () => createDataToken(), now);
}

/** Cache key of a token minted in a named workspace from outside the workspace console. */
export function namedTokenKey(workspaceName: string): string {
  return `named:${workspaceName}`;
}

/**
 * A data token minted in `workspaceName` explicitly (X-Lake-Workspace), for
 * calls made from the account console. Forget it with namedTokenKey(name).
 */
export function dataTokenIn(workspaceName: string, now: () => number = Date.now): Promise<DataToken> {
  return cached(namedTokenKey(workspaceName), () => createDataToken(workspaceName), now);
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
