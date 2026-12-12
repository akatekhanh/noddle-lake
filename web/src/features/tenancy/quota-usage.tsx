import { AlertTriangle } from "lucide-react";
import { cn } from "@/components/kit";
import { formatCount } from "@/lib/format";
import type { QuotaRow } from "./labels";

/** One quota as a meter: used of limit, with "Limit reached" in words when it is. */
export function QuotaMeter({ row }: { row: QuotaRow }) {
  const full = row.used >= row.limit;
  const ratio = row.limit > 0 ? Math.min(1, row.used / row.limit) : 1;
  return (
    <div className="flex flex-col gap-1">
      <div className="flex items-baseline justify-between gap-2 text-xs">
        <span className="text-foreground">{row.label}</span>
        <span className="text-ink tabular-nums">
          {formatCount(row.used)} of {formatCount(row.limit)}
        </span>
      </div>
      <div
        role="meter"
        aria-label={row.label}
        aria-valuemin={0}
        aria-valuemax={row.limit}
        aria-valuenow={Math.min(row.used, row.limit)}
        aria-valuetext={`${row.used} of ${row.limit}`}
        className="h-1.5 overflow-hidden rounded-full bg-subtle"
      >
        <div className={"h-full rounded-full bg-accent"} style={{ width: `${ratio * 100}%` }} />
      </div>
      {full ? (
        <span className="flex items-center gap-1 text-[11px] font-medium text-ink">
          <AlertTriangle aria-hidden className="size-3" />
          Limit reached
        </span>
      ) : null}
    </div>
  );
}

export function QuotaUsage({ rows, className }: { rows: QuotaRow[]; className?: string }) {
  return (
    <div className={cn("grid gap-3 sm:grid-cols-2", className)}>
      {rows.map((row) => (
        <QuotaMeter key={row.name} row={row} />
      ))}
    </div>
  );
}
