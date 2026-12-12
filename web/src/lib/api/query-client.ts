import { keepPreviousData, MutationCache, QueryCache, QueryClient } from "@tanstack/react-query";
import { isApiError } from "./errors";

// TanStack Query defaults for the console:
// - 30 s stale time, 10 min cache, no refetch on window focus;
// - no retry for 4xx answers (they will not change by retrying);
// - on 401 the user goes to /sign-in (business-spec errors: redirect_to_login),
//   except for calls that carry `meta: NO_SIGN_IN_REDIRECT` - the query
//   gateway answers 401 for a data token, not for the console session;
// - on 401/403/404 the query's cached data is evicted, so data the caller
//   lost access to never lingers on screen.
export const STALE_TIME_MS = 30_000;

/** Spread into useQuery options of server-paged tables to keep rows visible while the next page loads. */
export const pagedQueryOptions = { placeholderData: keepPreviousData } as const;

const EVICT = new Set([401, 403, 404]);

/** meta for queries and mutations whose 401 is not about the console session. */
export const NO_SIGN_IN_REDIRECT = { signInOn401: false } as const;

function redirectsOn401(meta: Record<string, unknown> | undefined): boolean {
  return meta?.signInOn401 !== false;
}

/** Sends the browser to a sign-in page (the account one by default) with `next` and the expired flag. */
export function redirectToSignIn(signInPath = "/sign-in"): void {
  if (typeof window === "undefined" || window.location.pathname.startsWith(signInPath)) return;
  const next = `${window.location.pathname}${window.location.search}`;
  // eslint-disable-next-line @next/next/no-location-assign-relative-destination -- a full page load drops every cached query of the old identity
  window.location.assign(`${signInPath}?expired=1&next=${encodeURIComponent(next)}`);
}

/** The platform console's 401 handler: its own sign-in, never the account one. */
export function redirectToPlatformSignIn(): void {
  redirectToSignIn("/platform/sign-in");
}

export function makeQueryClient(onUnauthenticated: () => void = () => redirectToSignIn()): QueryClient {
  return new QueryClient({
    queryCache: new QueryCache({
      onError(error, query) {
        if (!isApiError(error)) return;
        if (EVICT.has(error.status) && query.state.data !== undefined) {
          query.setState({ data: undefined, dataUpdatedAt: 0 });
        }
        if (error.status === 401 && redirectsOn401(query.meta)) onUnauthenticated();
      },
    }),
    mutationCache: new MutationCache({
      onError(error, _variables, _result, mutation) {
        if (isApiError(error) && error.status === 401 && redirectsOn401(mutation.meta)) onUnauthenticated();
      },
    }),
    defaultOptions: {
      queries: {
        staleTime: STALE_TIME_MS,
        gcTime: 10 * 60_000,
        refetchOnWindowFocus: false,
        retry: (failureCount, error) => !(isApiError(error) && error.status < 500) && failureCount < 2,
      },
      mutations: { retry: false },
    },
  });
}

/**
 * Refreshes a query after a write. A fetch already in flight started before
 * the write and would return stale data (TanStack dedupes into it on first
 * load), so cancel it first, then refetch.
 */
export async function refreshAfterWrite(client: QueryClient, queryKey: readonly unknown[]): Promise<void> {
  await client.cancelQueries({ queryKey });
  await client.invalidateQueries({ queryKey });
}
