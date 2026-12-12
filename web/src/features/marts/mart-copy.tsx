"use client";

import { RefreshCw } from "lucide-react";
import { useEffect } from "react";
import { Button, Chip, StatusPill, useToast } from "@/components/kit";
import { useJob } from "@/features/jobs/queries";
import { message } from "@/lib/api/errors";
import type { Mart } from "@/lib/api/types";
import { useInvalidateMarts, useRefreshMart } from "./queries";

/** True while the serving engine holds an older snapshot than the latest queued copy. */
export function isBehind(mart: Mart): boolean {
  return mart.served_snapshot_id !== mart.snapshot_id;
}

/**
 * The mart's last copy job (polled while it runs). When it succeeds the
 * mart list is re-read so served_snapshot_id catches up.
 */
export function useMartCopy(mart: Mart) {
  const copy = useJob(mart.last_job_id);
  const invalidate = useInvalidateMarts();
  const status = copy.data?.status;
  const behind = isBehind(mart);
  useEffect(() => {
    if (status === "succeeded" && behind) void invalidate();
  }, [status, behind, invalidate]);
  return status;
}

/** Served snapshot, with a muted note while a newer copy is queued or running. */
export function ServedSnapshot({ mart }: { mart: Mart }) {
  if (mart.served_snapshot_id === null || mart.served_snapshot_id === undefined) return <span className="text-muted">Not served yet</span>;
  return (
    <span className="inline-flex items-center gap-1.5 tabular-nums">
      {mart.served_snapshot_id}
      {isBehind(mart) ? <Chip>copying {mart.snapshot_id}</Chip> : null}
    </span>
  );
}

/** The last copy job's state; renders nothing until it is known. */
export function CopyState({ mart }: { mart: Mart }) {
  const status = useMartCopy(mart);
  return status ? <StatusPill status={status} /> : <span className="text-muted">-</span>;
}

/** Refresh: queues a copy of the source table's current snapshot. */
export function RefreshMartButton({ mart, iconOnly = false }: { mart: Mart; iconOnly?: boolean }) {
  const refresh = useRefreshMart();
  const { toast } = useToast();
  return (
    <Button
      size="sm"
      variant={iconOnly ? "ghost" : "secondary"}
      iconOnly={iconOnly}
      icon={RefreshCw}
      aria-label={`Refresh mart ${mart.name}`}
      title="Copy the source table's current snapshot"
      loading={refresh.isPending}
      onClick={(event) => {
        event.stopPropagation();
        refresh.mutate(mart.id, {
          onSuccess: (next) => toast({ title: message("job_queued"), description: `Refreshing mart ${next.name}.` }),
          onError: (error) => toast({ title: "Could not refresh", description: error.message, tone: "error" }),
        });
      }}
    >
      {iconOnly ? null : "Refresh"}
    </Button>
  );
}
