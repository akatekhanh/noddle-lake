"use client";

import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { formatTimestamp } from "@/lib/format";
import type { SyncedTable } from "@/lib/api/types";
import { JobState } from "../shared/job-state";
import { oltpKeys } from "../queries";
import { useTrackedJob } from "../use-tracked-job";

/** Sync progress from the last sync_table job, and the snapshot Postgres holds. */
export function SyncState({ instance, table }: { instance: string; table: SyncedTable }) {
  const ws = useWorkspaceRoute().workspace.id;
  const job = useTrackedJob(table.last_job_id, oltpKeys.synced(ws, instance));
  const synced = table.synced_snapshot_id !== null && table.synced_snapshot_id !== undefined;
  return (
    <div className="flex flex-col items-start gap-0.5">
      <JobState
        job={job.data}
        labels={{ pending: "Queued", running: "Syncing", succeeded: "Synced", failed: "Sync failed" }}
        fallback={synced ? ["succeeded", "Synced"] : ["pending", "Not synced yet"]}
      />
      <span className="max-w-48 text-[11px] break-all whitespace-normal text-muted">
        {synced ? `Holds snapshot ${table.synced_snapshot_id}` : `Copying snapshot ${table.snapshot_id}`}
      </span>
      {synced ? <span className="text-[11px] whitespace-normal text-muted">{formatTimestamp(table.synced_at)}</span> : null}
    </div>
  );
}
