import { StatTile } from "@/components/kit";
import type { QueryHistoryEntry } from "@/lib/api/endpoints/insights";
import { formatDuration, formatPercent } from "@/lib/format";

function percentile(sorted: number[], p: number): number | null {
  if (sorted.length === 0) return null;
  return sorted[Math.min(sorted.length - 1, Math.ceil((p / 100) * sorted.length) - 1)]!;
}

/** KPIs over the history pages loaded so far (the API returns no totals, so the hint says "loaded"). */
export function HistorySummary({ rows, more }: { rows: QueryHistoryEntry[] | undefined; more: boolean }) {
  const loading = rows === undefined;
  const list = rows ?? [];
  const failed = list.filter((r) => r.status === "failed").length;
  const durations = list
    .map((r) => r.duration_ms)
    .filter((d): d is number => typeof d === "number")
    .sort((a, b) => a - b);
  const principals = new Set(list.map((r) => r.principal)).size;
  const hint = more ? "of the loaded pages" : "in this range";
  return (
    <div className="mb-3 grid grid-cols-2 gap-2 lg:grid-cols-4">
      <StatTile label="Statements" loading={loading} value={`${list.length}${more ? "+" : ""}`} hint={`${principals} ${principals === 1 ? "principal" : "principals"}`} />
      <StatTile label="Failed" loading={loading} value={failed} alert={failed > 0} hint={list.length ? `${formatPercent(failed, list.length)} ${hint}` : undefined} />
      <StatTile label="Median duration" loading={loading} value={formatDuration(percentile(durations, 50))} hint={hint} />
      <StatTile label="p95 duration" loading={loading} value={formatDuration(percentile(durations, 95))} hint={hint} />
    </div>
  );
}
