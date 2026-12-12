import type { AuditQuery } from "@/lib/api/endpoints/audit";
import type { AuditOutcome } from "@/lib/api/types";

// Audit filters live in the URL (useUrlState): ?window=, ?from=, ?to= (epoch
// ms, custom window only), ?principal=, ?action=, ?outcome=, ?ws= (account
// listing only). Paging is ?cursor= (the page token) and the open event is
// ?event=. Every filter is applied by the API, never on the client.

export type AuditWindowId = "1h" | "24h" | "7d" | "30d" | "all" | "custom";

const HOUR = 3_600_000;
const DAY = 24 * HOUR;

export const AUDIT_WINDOWS: { value: AuditWindowId; label: string; ms: number | null }[] = [
  { value: "1h", label: "Last hour", ms: HOUR },
  { value: "24h", label: "Last 24 hours", ms: DAY },
  { value: "7d", label: "Last 7 days", ms: 7 * DAY },
  { value: "30d", label: "Last 30 days", ms: 30 * DAY },
  { value: "all", label: "All retained", ms: null },
  { value: "custom", label: "Custom range", ms: null },
];

export const DEFAULT_WINDOW: AuditWindowId = "24h";

export type AuditFilters = {
  window: AuditWindowId;
  /** Custom window only: epoch ms, inclusive. */
  from: number | null;
  /** Custom window only: epoch ms, exclusive. */
  to: number | null;
  principal: string;
  action: string;
  outcome: AuditOutcome | null;
  /** Account listing only. */
  workspaceId: string | null;
};

/** URL keys a filter change resets (the page and the open event go with it). */
export const PAGING_RESET = { cursor: null, event: null } as const;

function parseMs(raw: string | null): number | null {
  if (raw === null || raw.trim() === "") return null;
  const value = Number(raw);
  return Number.isFinite(value) ? value : null;
}

export function readAuditFilters(get: (key: string) => string | null): AuditFilters {
  const window = AUDIT_WINDOWS.find((w) => w.value === get("window"))?.value ?? DEFAULT_WINDOW;
  const outcome = get("outcome");
  return {
    window,
    from: window === "custom" ? parseMs(get("from")) : null,
    to: window === "custom" ? parseMs(get("to")) : null,
    principal: get("principal")?.trim() ?? "",
    action: get("action")?.trim() ?? "",
    outcome: outcome === "success" || outcome === "failure" ? outcome : null,
    workspaceId: get("ws") || null,
  };
}

/** Whether anything narrows the listing beyond the default window. */
export function hasActiveFilters(filters: AuditFilters): boolean {
  return (
    filters.window !== DEFAULT_WINDOW ||
    filters.principal !== "" ||
    filters.action !== "" ||
    filters.outcome !== null ||
    filters.workspaceId !== null
  );
}

/** The API query for the filters; a preset window ends now and starts its length before. */
export function toAuditQuery(filters: AuditFilters, now: number): AuditQuery {
  const preset = AUDIT_WINDOWS.find((w) => w.value === filters.window);
  const query: AuditQuery = {
    principal: filters.principal || undefined,
    action: filters.action || undefined,
    outcome: filters.outcome ?? undefined,
    workspaceId: filters.workspaceId ?? undefined,
  };
  if (preset?.ms) query.startTime = now - preset.ms;
  if (filters.window === "custom") {
    if (filters.from !== null) query.startTime = filters.from;
    if (filters.to !== null) query.endTime = filters.to;
  }
  return query;
}

/** "2026-12-11T09:30" in local time, for a datetime-local input. */
export function toLocalInput(ms: number | null): string {
  if (ms === null) return "";
  const date = new Date(ms);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

/** Epoch ms of a datetime-local value (local time), or null when empty or invalid. */
export function fromLocalInput(value: string): number | null {
  if (value === "") return null;
  const ms = new Date(value).getTime();
  return Number.isFinite(ms) ? ms : null;
}

/** success below 400, failure from 400 (the API's outcome filter). */
export function outcomeOf(statusCode: number): AuditOutcome {
  return statusCode < 400 ? "success" : "failure";
}
