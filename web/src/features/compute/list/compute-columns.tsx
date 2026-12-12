"use client";

import Link from "next/link";
import type { Column } from "@/components/kit";
import type { Compute } from "@/lib/api/endpoints/compute";
import { computeAccess, KIND_LABEL, RUN_MODE_LABEL } from "../model";
import { ComputeStatePill } from "../shared/compute-state";
import { EngineBadge } from "../shared/engine-badge";
import { StartStopButton } from "../shared/start-stop";

/**
 * Compute list columns - six physical ones (conventions: dense tables); kind,
 * run mode and size sit under the engine badge.
 */
export function computeColumns(root: string, me: string): Column<Compute>[] {
  return [
    {
      id: "name",
      header: "Name",
      flex: true,
      cell: (row) => (
        <Link href={`${root}/compute/${encodeURIComponent(row.id)}`} className="font-medium break-words text-ink hover:text-accent hover:underline">
          {row.name}
        </Link>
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
    { id: "owner", header: "Owner", cell: (row) => row.owner, sortValue: (row) => row.owner, hideBelow: "md" },
    // Start / stop need CAN_MANAGE (Compute.caller_level).
    { id: "actions", header: "Actions", cell: (row) => (computeAccess(row).canManage ? <StartStopButton compute={row} variant="ghost" /> : null) },
  ];
}
