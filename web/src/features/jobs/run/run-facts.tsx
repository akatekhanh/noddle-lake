import type { ReactNode } from "react";
import { formatDuration, formatTimestamp } from "@/lib/format";
import type { Job } from "@/lib/api/types";
import { jobDuration, kindLabel } from "../job-format";

type Fact = { label: string; value: ReactNode; mono?: boolean };

/** Key facts of a run as a definition list. */
export function RunFacts({ job, me, now }: { job: Job; me: string; now: number }) {
  const facts: Fact[] = [
    { label: "Kind", value: kindLabel(job.kind) },
    { label: "Run as", value: job.run_as === me ? `${job.run_as} (you)` : (job.run_as ?? "-") },
    { label: "Owner", value: job.owner ?? "-" },
    { label: "Attempts", value: `${job.attempt} of ${job.max_attempts}` },
    { label: "Claimed by", value: job.claimed_by ?? "-", mono: Boolean(job.claimed_by) },
    { label: "Lease expires", value: formatTimestamp(job.lease_expires_at) },
    { label: "Created", value: formatTimestamp(job.created_at) },
    { label: "Finished", value: formatTimestamp(job.finished_at) },
    { label: "Duration", value: formatDuration(jobDuration(job, now)) },
    { label: "Run id", value: job.id, mono: true },
  ];
  return (
    <dl className="grid grid-cols-[max-content_1fr] gap-x-4 gap-y-1.5">
      {facts.map((fact) => (
        <div key={fact.label} className="contents">
          <dt className="text-xs text-muted">{fact.label}</dt>
          <dd className={fact.mono ? "font-mono text-xs break-all text-foreground" : "text-[13px] break-words text-foreground tabular-nums"}>{fact.value}</dd>
        </div>
      ))}
    </dl>
  );
}
