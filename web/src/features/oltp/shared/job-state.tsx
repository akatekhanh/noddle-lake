"use client";

import { StatusPill } from "@/components/kit";
import type { Job } from "@/lib/api/types";

type Labels = { pending: string; running: string; succeeded: string; failed: string; cancelled?: string };

type Props = {
  job: Job | undefined;
  labels: Labels;
  /** Shown when the job cannot be read: [canonical status, label]. */
  fallback: [string, string];
};

/** Status of an oltp object from its last job, with the job error under it when it failed. */
export function JobState({ job, labels, fallback }: Props) {
  if (!job) return <StatusPill status={fallback[0]} label={fallback[1]} />;
  const label = job.status === "cancelled" ? (labels.cancelled ?? "Cancelled") : labels[job.status];
  return (
    <div className="flex flex-col items-start gap-0.5">
      <StatusPill status={job.status} label={label} />
      {job.status === "failed" && job.error ? <span className="max-w-48 text-[11px] break-words whitespace-normal text-destructive">{job.error}</span> : null}
      {job.status === "pending" && job.attempt === 0 ? <span className="max-w-48 text-[11px] whitespace-normal text-muted">Waiting for a data-plane agent</span> : null}
    </div>
  );
}
