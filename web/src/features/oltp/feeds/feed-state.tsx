"use client";

import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { ChangeFeed } from "@/lib/api/types";
import { JobState } from "../shared/job-state";
import { oltpKeys } from "../queries";
import { useTrackedJob } from "../use-tracked-job";

/**
 * A feed's last run and how far it has applied. Before the first applied
 * LSN the feed is still backfilling (copying the source's existing rows as
 * of the slot's consistent point).
 */
export function FeedState({ instance, feed }: { instance: string; feed: ChangeFeed }) {
  const ws = useWorkspaceRoute().workspace.id;
  const job = useTrackedJob(feed.last_job_id, oltpKeys.feeds(ws, instance));
  const applied = feed.applied_lsn ?? null;
  return (
    <div className="flex flex-col items-start gap-0.5">
      <JobState
        job={job.data}
        labels={{ pending: "Queued", running: applied ? "Applying" : "Backfilling", succeeded: "Up to date", failed: "Run failed" }}
        fallback={applied ? ["succeeded", "Applied"] : ["pending", "Backfill pending"]}
      />
      <span className="max-w-48 text-[11px] break-all whitespace-normal text-muted">
        {applied ? (
          <>
            Applied through LSN <span className="font-mono">{applied}</span>
          </>
        ) : (
          "Nothing applied yet; the first run backfills existing rows."
        )}
      </span>
    </div>
  );
}
