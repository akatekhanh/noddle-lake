"use client";

import { formatAbsolute, formatRelative } from "@/lib/format";
import { Hint } from "./hint";
import { useNow } from "./use-now";

type Props = {
  ms: number | null | undefined;
  /** Reference time; defaults to a clock that ticks every 30 s. */
  now?: number;
  /** Text when `ms` is missing. */
  fallback?: string;
  className?: string;
};

/** "3 min ago", with the exact local time in a tooltip and a machine-readable dateTime. */
export function RelativeTime({ ms, now, fallback = "-", className }: Props) {
  const clock = useNow();
  if (ms === null || ms === undefined) return <span className={className ?? "text-muted"}>{fallback}</span>;
  const absolute = formatAbsolute(ms);
  return (
    <Hint label={absolute}>
      <time dateTime={new Date(ms).toISOString()} aria-label={absolute} className={className ?? "tabular-nums"}>
        {formatRelative(ms, now ?? clock)}
      </time>
    </Hint>
  );
}
