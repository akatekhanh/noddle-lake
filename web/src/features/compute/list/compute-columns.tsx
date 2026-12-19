"use client";

import type { Column } from "@/components/kit";
import { CopyButton, NameCell, PrincipalChip, RelativeTime } from "@/components/patterns";
import type { Compute } from "@/lib/api/endpoints/compute";
import { computeAccess, KIND_LABEL, RUN_MODE_LABEL } from "../model";
import { ComputeStatePill } from "../shared/compute-state";
import { EngineBadge } from "../shared/engine-badge";
import { StartStopButton } from "../shared/start-stop";

/**
 * Compute list columns - five physical ones plus hover actions (conventions:
 * dense tables); kind, run mode and size sit under the engine badge, the
 * heartbeat and auto-stop under the name.
 */
export function computeColumns(root: string, me: string): Column<Compute>[] {
  return [
    {
      id: "name",
      header: "Name",
      flex: true,
      cell: (row) => (
        <NameCell
          name={row.name}
          href={`${root}/compute/${encodeURIComponent(row.id)}`}
          secondary={
            <>
              {row.run_mode === "attached" ? (
                <span>
                  heartbeat <RelativeTime ms={row.last_heartbeat_at} fallback="never" className="tabular-nums" />
                </span>
              ) : row.auto_stop_minutes ? (
                <span>auto-stop {row.auto_stop_minutes} min</span>
              ) : (
                <span>no auto-stop</span>
              )}
              {row.run_mode === "managed" && row.max_workers ? <span>max {row.max_workers} workers</span> : null}
              {row.state === "error" && row.state_message ? <span className="break-words text-destructive">{row.state_message}</span> : null}
            </>
          }
        />
      ),
      sortValue: (row) => row.name,
      flags: (row) => [...(row.placement === "serverless" ? ["serverless"] : []), ...(row.owner === me ? ["yours"] : [])],
    },
    {
      id: "engine",
      header: "Engine",
      cell: (row) => (
        <div className="flex flex-col gap-0.5">
          <EngineBadge engine={row.engine} />
          <span className="text-[11px] whitespace-nowrap text-muted">
            {[KIND_LABEL[row.kind], RUN_MODE_LABEL[row.run_mode].toLowerCase(), row.size].filter(Boolean).join(", ")}
          </span>
        </div>
      ),
      sortValue: (row) => `${row.engine} ${row.kind}`,
    },
    { id: "state", header: "State", cell: (row) => <ComputeStatePill compute={row} />, sortValue: (row) => row.state },
    {
      id: "jobs",
      header: "Running / queued",
      numeric: true,
      cell: (row) => (
        <span className="tabular-nums" aria-label={`${row.running_jobs ?? 0} running, ${row.queued_jobs ?? 0} queued`}>
          {row.running_jobs ?? 0} / {row.queued_jobs ?? 0}
        </span>
      ),
      sortValue: (row) => (row.running_jobs ?? 0) + (row.queued_jobs ?? 0),
      hideBelow: "sm",
    },
    {
      id: "owner",
      header: "Owner",
      cell: (row) => (
        <div className="flex flex-col gap-0.5">
          <PrincipalChip name={row.owner} />
          <RelativeTime ms={row.created_at} className="text-[11px] text-muted tabular-nums" />
        </div>
      ),
      sortValue: (row) => row.owner,
      hideBelow: "md",
    },
  ];
}

/** Hover actions: copy the id; start / stop for CAN_MANAGE (Compute.caller_level). */
export function computeActions(row: Compute) {
  return (
    <>
      <CopyButton value={row.id} label="Copy compute id" />
      {computeAccess(row).canManage ? <StartStopButton compute={row} variant="ghost" /> : null}
    </>
  );
}
