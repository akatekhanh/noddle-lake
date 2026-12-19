"use client";

import { useQuery } from "@tanstack/react-query";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { isApiError } from "@/lib/api/errors";
import { getTrace, listTraces } from "./gateway-client";

// Trace hooks of one serving endpoint (AI gateway, data plane). Refusals
// (no inference table, no SELECT on the traces table) are not retried.

export const TRACE_WINDOWS = [
  { value: 3_600_000, label: "Last hour" },
  { value: 86_400_000, label: "Last 24 hours" },
  { value: 7 * 86_400_000, label: "Last 7 days" },
] as const;

export const MAX_TRACES = 200;

export const traceKeys = {
  list: (ws: string, name: string, windowMs: number, errorsOnly: boolean) => ["ai", ws, "traces", name, "list", windowMs, errorsOnly] as const,
  trace: (ws: string, name: string, traceId: string) => ["ai", ws, "traces", name, "trace", traceId] as const,
};

function retryable(count: number, error: unknown): boolean {
  if (isApiError(error) && error.status < 500) return false;
  return count < 2;
}

/** Traces of the last `windowMs`, newest first; the window ends when the query runs. */
export function useTraces(name: string, windowMs: number, errorsOnly: boolean, enabled: boolean) {
  const { workspace } = useWorkspaceRoute();
  return useQuery({
    queryKey: traceKeys.list(workspace.id, name, windowMs, errorsOnly),
    queryFn: () => {
      const end = Date.now();
      return listTraces(workspace.name, name, { startTime: end - windowMs, endTime: end, maxResults: MAX_TRACES, errorsOnly });
    },
    enabled,
    retry: retryable,
    staleTime: 15_000,
  });
}

export function useTrace(name: string, traceId: string | null) {
  const { workspace } = useWorkspaceRoute();
  return useQuery({
    queryKey: traceKeys.trace(workspace.id, name, traceId ?? ""),
    queryFn: () => getTrace(workspace.name, name, traceId!),
    enabled: traceId !== null,
    retry: retryable,
    staleTime: 5 * 60_000,
  });
}
