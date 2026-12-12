import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { listComputes } from "@/lib/api/endpoints/compute";
import { getComputeHealth, getStatementProfile, listQueryHistory, type QueryHistoryFilter } from "@/lib/api/endpoints/insights";
import { NO_SIGN_IN_REDIRECT } from "@/lib/api/query-client";

// Query keys and hooks of the Query insights area, per workspace. History
// and health are M1 (control plane); profiles are M2 and come from the data
// plane's query gateway, kept only in this tab's memory cache.
export const insightsKeys = {
  all: (ws: string) => ["insights", ws] as const,
  history: (ws: string, filter: QueryHistoryFilter) => ["insights", ws, "history", filter] as const,
  profile: (ws: string, id: string) => ["insights", ws, "profile", id] as const,
  computes: (ws: string) => ["insights", ws, "computes"] as const,
  health: (ws: string, id: string, window: number) => ["insights", ws, "health", id, window] as const,
};

/** Health refreshes this often while shown. */
export const HEALTH_REFRESH_MS = 30_000;

function useWs(): { id: string; name: string } {
  return useWorkspaceRoute().workspace;
}

export function useQueryHistory(filter: QueryHistoryFilter) {
  const ws = useWs();
  return useInfiniteQuery({
    queryKey: insightsKeys.history(ws.id, filter),
    queryFn: ({ pageParam }) => listQueryHistory({ ...filter, ...(pageParam ? { page_token: pageParam } : {}) }),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (last) => last.next_page_token || undefined,
  });
}

/** Text and operator profile of one statement, fetched from the data plane once `enabled`. */
export function useStatementProfile(id: string, enabled: boolean) {
  const ws = useWs();
  return useQuery({
    queryKey: insightsKeys.profile(ws.id, id),
    queryFn: () => getStatementProfile(ws.name, id),
    enabled,
    retry: false,
    meta: NO_SIGN_IN_REDIRECT,
  });
}

/** Every compute the caller can use (warehouses and job pools). */
export function useInsightComputes() {
  const ws = useWs();
  return useQuery({ queryKey: insightsKeys.computes(ws.id), queryFn: () => listComputes() });
}

export function useComputeHealth(id: string, windowMinutes: number) {
  const ws = useWs();
  return useQuery({
    queryKey: insightsKeys.health(ws.id, id, windowMinutes),
    queryFn: () => getComputeHealth(id, windowMinutes),
    retry: false,
    refetchInterval: HEALTH_REFRESH_MS,
    refetchIntervalInBackground: false,
  });
}
