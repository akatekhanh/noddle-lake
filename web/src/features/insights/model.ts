import type { QueryHistoryFilter, QuerySource, QueryStatus } from "@/lib/api/endpoints/insights";

// Vocabulary and URL filters of the Query insights area. Filters live in the
// URL (?view, compute, principal, status, range, min); the time range is
// anchored to the moment the page loaded or was refreshed, so query keys stay
// stable between renders.

export const VIEWS = ["history", "slow", "failed", "health"] as const;
export type View = (typeof VIEWS)[number];

export const RANGES = [
  { value: "1h", label: "Last hour", ms: 3_600_000 },
  { value: "24h", label: "Last 24 hours", ms: 86_400_000 },
  { value: "7d", label: "Last 7 days", ms: 7 * 86_400_000 },
  { value: "30d", label: "Last 30 days", ms: 30 * 86_400_000 },
] as const;
export const DEFAULT_RANGE = "24h";

export const MIN_DURATIONS = [
  { value: "0", label: "Any duration" },
  { value: "1000", label: "At least 1 s" },
  { value: "10000", label: "At least 10 s" },
  { value: "60000", label: "At least 1 min" },
  { value: "300000", label: "At least 5 min" },
] as const;
/** The slow view's floor unless the min filter says otherwise. */
export const SLOW_MS = 10_000;

export const STATUSES: readonly QueryStatus[] = ["running", "succeeded", "failed", "cancelled"];
export const STATUS_LABEL: Record<QueryStatus, string> = { running: "Running", succeeded: "Succeeded", failed: "Failed", cancelled: "Cancelled" };

export const SOURCE_LABEL: Record<QuerySource, string> = {
  sql_editor: "SQL editor",
  job: "Job",
  workflow: "Workflow",
  dashboard: "Dashboard",
  api: "API",
};

export type HistoryParams = {
  view: View;
  compute: string | null;
  principal: string | null;
  status: string | null;
  range: string | null;
  min: string | null;
};

export function parseView(raw: string | null): View {
  return raw !== null && (VIEWS as readonly string[]).includes(raw) ? (raw as View) : "history";
}

function rangeMs(range: string | null): number {
  return (RANGES.find((r) => r.value === range) ?? RANGES.find((r) => r.value === DEFAULT_RANGE)!).ms;
}

/** The listQueryHistory filter of a view and its URL params, at time `anchor`. */
export function historyFilter(params: HistoryParams, anchor: number): QueryHistoryFilter {
  const filter: QueryHistoryFilter = { start_time: anchor - rangeMs(params.range) };
  if (params.compute) filter.compute_id = params.compute;
  if (params.principal) filter.principal = params.principal;
  const status = params.view === "failed" ? "failed" : params.status;
  if (status && (STATUSES as readonly string[]).includes(status)) filter.status = status as QueryStatus;
  const min = Number(params.min ?? 0);
  if (Number.isFinite(min) && min > 0) filter.min_duration_ms = min;
  else if (params.view === "slow") filter.min_duration_ms = SLOW_MS;
  return filter;
}
