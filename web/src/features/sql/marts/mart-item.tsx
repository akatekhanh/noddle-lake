"use client";

import { RefreshCw } from "lucide-react";
import { useEffect } from "react";
import { Button, StatusPill, useToast } from "@/components/kit";
import { useJob } from "@/features/jobs/queries";
import { message } from "@/lib/api/errors";
import type { Mart } from "@/lib/api/types";
import { useInvalidateMarts, useRefreshMart } from "../queries";

type Props = { mart: Mart; onQuery: (mart: Mart) => void };

/** One mart: name (click to query it), source table, copy state and refresh. */
export function MartItem({ mart, onQuery }: Props) {
  const copy = useJob(mart.last_job_id);
  const refresh = useRefreshMart();
  const invalidate = useInvalidateMarts();
  const { toast } = useToast();
  const status = copy.data?.status;
  const stale = mart.served_snapshot_id !== mart.snapshot_id;

  useEffect(() => {
    // The copy finished: re-read the mart so served_snapshot_id catches up.
    if (status === "succeeded" && stale) void invalidate();
  }, [status, stale, invalidate]);

  return (
    <li className="flex items-start gap-2 border-b border-parchment px-3 py-2 last:border-b-0">
      <div className="min-w-0 flex-1">
        <button
          type="button"
          onClick={() => onQuery(mart)}
          title={`Query ${mart.name}`}
          className="block max-w-full truncate font-mono text-[13px] font-medium text-ink hover:underline hover:decoration-ochre"
        >
          {mart.name}
        </button>
        <p className="truncate text-[11px] text-muted" title={mart.source_table}>
          from {mart.source_table}
        </p>
        <div className="mt-1 flex flex-wrap items-center gap-1.5 text-[11px] text-muted">
          {status ? (
            <>
              <span>Copy</span>
              <StatusPill status={status} />
            </>
          ) : null}
          <span className="tabular-nums">{mart.served_snapshot_id ? `snapshot ${mart.served_snapshot_id}` : "not served yet"}</span>
        </div>
        {refresh.error ? <p className="mt-1 text-[11px] text-destructive">{refresh.error.message}</p> : null}
      </div>
      <Button
        size="sm"
        variant="ghost"
        iconOnly
        icon={RefreshCw}
        aria-label={`Refresh mart ${mart.name}`}
        title="Copy the source table's current snapshot"
        loading={refresh.isPending}
        onClick={() =>
          refresh.mutate(mart.id, { onSuccess: (next) => toast({ title: message("job_queued"), description: `Refreshing mart ${next.name}.` }) })
        }
      />
    </li>
  );
}
