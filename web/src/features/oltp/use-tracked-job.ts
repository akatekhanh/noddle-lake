"use client";

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef } from "react";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { getJob } from "@/lib/api/endpoints/jobs";
import { pollWhile } from "@/lib/api/polling";
import type { Job, JobStatus } from "@/lib/api/types";
import { oltpKeys } from "./queries";

export function isActiveStatus(status: JobStatus | undefined): boolean {
  return status === "pending" || status === "running";
}

/**
 * The last job of an oltp object (provision, sync, change feed run), polled
 * while it is pending or running. When it finishes, `refresh` (the object's
 * list) is invalidated so new state such as synced_snapshot_id shows. The job
 * may be unreadable (CAN_VIEW is per job); callers then fall back to the
 * object's own fields.
 */
export function useTrackedJob(jobId: string | undefined, refresh: readonly unknown[], enabled = true) {
  const ws = useWorkspaceRoute().workspace.id;
  const client = useQueryClient();
  const job = useQuery<Job>({
    queryKey: oltpKeys.job(ws, jobId ?? ""),
    queryFn: () => getJob(jobId!),
    enabled: enabled && Boolean(jobId),
    retry: false,
    ...pollWhile<Job>((data) => isActiveStatus(data?.status)),
  });
  const status = job.data?.status;
  const previous = useRef(status);
  const refreshKey = JSON.stringify(refresh);
  useEffect(() => {
    if (isActiveStatus(previous.current) && status && !isActiveStatus(status)) {
      void client.invalidateQueries({ queryKey: JSON.parse(refreshKey) as unknown[] });
    }
    previous.current = status;
  }, [client, refreshKey, status]);
  return job;
}
