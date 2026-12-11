// Adaptive polling: tighten only while something is in flight, otherwise
// stop. Polling never runs in background tabs (refetchIntervalInBackground
// false) and resumes when the tab is visible again.
export const ACTIVE_POLL_MS = 2_000;

/**
 * Spread into useQuery options: polls every ACTIVE_POLL_MS while
 * `isActive(data)` holds, and not at all otherwise.
 */
export function pollWhile<T>(isActive: (data: T | undefined) => boolean, intervalMs = ACTIVE_POLL_MS) {
  return {
    refetchInterval: (query: { state: { data: T | undefined } }) => (isActive(query.state.data) ? intervalMs : false),
    refetchIntervalInBackground: false,
  } as const;
}
