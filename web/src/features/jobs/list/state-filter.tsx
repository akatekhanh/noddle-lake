"use client";

import { cn, STATUS, normalizeStatus } from "@/components/kit";
import type { JobStatus } from "@/lib/api/types";
import { JOB_STATES } from "../job-format";

type Props = {
  value: JobStatus | null;
  counts: Record<JobStatus, number> | null;
  onChange: (next: JobStatus | null) => void;
};

/** State filter chips (All, Pending, Running...) with counts; the choice lives in ?state=. */
export function StateFilter({ value, counts, onChange }: Props) {
  const total = counts ? Object.values(counts).reduce((sum, n) => sum + n, 0) : null;
  const options: { state: JobStatus | null; label: string; count: number | null }[] = [
    { state: null, label: "All", count: total },
    ...JOB_STATES.map((state) => ({ state, label: STATUS[normalizeStatus(state)].label, count: counts?.[state] ?? null })),
  ];
  return (
    <div role="group" aria-label="Filter runs by state" className="flex flex-wrap gap-1.5">
      {options.map((option) => {
        const active = option.state === value;
        const Icon = option.state ? STATUS[normalizeStatus(option.state)].icon : null;
        return (
          <button
            key={option.label}
            type="button"
            aria-pressed={active}
            onClick={() => onChange(option.state)}
            className={cn(
              "inline-flex h-7 items-center gap-1.5 rounded-md border px-2.5 text-xs font-medium",
              active ? "border-ink bg-ink text-background" : "border-parchment bg-background text-foreground hover:bg-parchment/60",
            )}
          >
            {Icon ? <Icon aria-hidden className="size-3.5" /> : null}
            {option.label}
            {option.count !== null ? <span className="tabular-nums opacity-70">{option.count}</span> : null}
          </button>
        );
      })}
    </div>
  );
}
