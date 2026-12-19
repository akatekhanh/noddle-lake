import type { ReactNode } from "react";
import { cn } from "./cn";

type BarProps = {
  /** 0..max; omit for an indeterminate bar. */
  value?: number;
  max?: number;
  "aria-label": string;
  size?: "sm" | "md";
  className?: string;
};

/** Thin accent progress bar; turns destructive when value exceeds max (over quota). */
export function ProgressBar({ value, max = 100, size = "sm", className, ...aria }: BarProps) {
  const known = value !== undefined && Number.isFinite(value) && max > 0;
  const ratio = known ? value / max : 0;
  const over = known && ratio > 1;
  return (
    <div
      role="progressbar"
      aria-label={aria["aria-label"]}
      aria-valuemin={known ? 0 : undefined}
      aria-valuemax={known ? max : undefined}
      aria-valuenow={known ? value : undefined}
      className={cn("w-full overflow-hidden rounded-full bg-subtle", size === "sm" ? "h-1" : "h-1.5", className)}
    >
      <div
        className={cn("h-full rounded-full", over ? "bg-destructive" : "bg-accent", !known && "w-1/3 animate-shimmer")}
        style={known ? { width: `${Math.min(100, Math.max(0, ratio * 100))}%` } : undefined}
      />
    </div>
  );
}

type MeterProps = {
  label: string;
  used: number;
  /** null: no limit (the bar is hidden, only the usage is shown). */
  limit: number | null;
  /** Formats both numbers, e.g. formatCount or a byte formatter. */
  format?: (value: number) => string;
  /** Unit after the numbers ("workspaces"). */
  unit?: string;
  hint?: ReactNode;
  className?: string;
};

/** Quota usage: label, "used / limit unit" and a bar. Real counts only. */
export function UsageMeter({ label, used, limit, format = (v) => new Intl.NumberFormat().format(v), unit, hint, className }: MeterProps) {
  const over = limit !== null && used > limit;
  return (
    <div className={cn("flex min-w-0 flex-col gap-1", className)}>
      <div className="flex items-baseline justify-between gap-2 text-xs">
        <span className="truncate text-muted">{label}</span>
        <span className={cn("num shrink-0 font-medium", over ? "text-destructive" : "text-foreground")}>
          {format(used)}
          {limit !== null ? <span className="text-muted"> / {format(limit)}</span> : null}
          {unit ? <span className="font-normal text-muted"> {unit}</span> : null}
        </span>
      </div>
      {limit !== null ? <ProgressBar aria-label={`${label}: ${format(used)} of ${format(limit)}`} value={used} max={limit} /> : null}
      {hint ? <div className="text-2xs text-muted">{hint}</div> : null}
    </div>
  );
}
