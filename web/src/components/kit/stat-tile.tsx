import type { ReactNode } from "react";
import { Skeleton } from "./skeleton";

type Props = { label: string; value: ReactNode; hint?: ReactNode; loading?: boolean };

export function StatTile({ label, value, hint, loading = false }: Props) {
  return (
    <div className="rounded-lg border border-parchment bg-background px-4 py-3">
      <div className="text-[10px] font-semibold tracking-wider text-muted uppercase">{label}</div>
      <div className="mt-1 text-xl font-semibold text-ink tabular-nums">
        {loading ? <Skeleton className="h-6 w-12" /> : value}
      </div>
      {hint ? <div className="mt-0.5 text-xs text-muted">{hint}</div> : null}
    </div>
  );
}
