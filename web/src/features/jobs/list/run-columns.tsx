import { StatusPill, type Column } from "@/components/kit";
import { CopyButton, CopyId, NameCell, PrincipalChip, RelativeTime } from "@/components/patterns";
import { formatCount, formatDuration } from "@/lib/format";
import type { Job } from "@/lib/api/types";
import { holdsAtLeast, isActive, jobDuration, kindLabel, runSummary } from "../job-format";
import { CancelRun } from "../run/cancel-run";

/** Chips of a run that called AI functions: that it did, and its row errors. */
function aiFlags(job: Job): string[] {
  if (!job.ai_usage) return [];
  const errors = job.ai_usage.failed_rows;
  return ["AI functions", ...(errors > 0 ? [`${formatCount(errors)} row ${errors === 1 ? "error" : "errors"}`] : [])];
}

/** Columns of the runs table (six at most; only "Run" wraps). */
export function runColumns(now: number): Column<Job>[] {
  return [
    {
      id: "run",
      header: "Run",
      flex: true,
      sortValue: (job) => job.kind,
      cell: (job) => {
        const what = runSummary(job);
        return (
          <NameCell
            name={kindLabel(job.kind)}
            secondary={
              <>
                <CopyId value={job.id} short={8} label="Copy run id" />
                {what ? <span className="font-mono break-all">{what}</span> : null}
                {job.error ? <span className="break-words text-destructive">{job.error.split("\n")[0]}</span> : null}
              </>
            }
          />
        );
      },
      flags: (job) => [...(job.attempt > 1 ? [`retry ${job.attempt - 1}`] : []), ...aiFlags(job)],
    },
    {
      id: "state",
      header: "State",
      sortValue: (job) => job.status,
      cell: (job) => (
        <div className="flex flex-col items-start gap-0.5">
          <StatusPill status={job.status} />
          <span className="text-[11px] text-muted tabular-nums">
            attempt {job.attempt}/{job.max_attempts}
          </span>
        </div>
      ),
    },
    {
      id: "run_as",
      header: "Run as",
      hideBelow: "sm",
      sortValue: (job) => job.run_as ?? "",
      cell: (job) => (
        <div className="flex flex-col gap-0.5">
          <PrincipalChip name={job.run_as} />
          {job.owner && job.owner !== job.run_as ? <span className="text-[11px] text-muted">owner {job.owner}</span> : null}
        </div>
      ),
    },
    {
      id: "created",
      header: "Created",
      hideBelow: "md",
      sortValue: (job) => job.created_at,
      cell: (job) => (
        <div className="flex flex-col gap-0.5">
          <RelativeTime ms={job.created_at} />
          {job.claimed_by ? <span className="font-mono text-[11px] text-muted">{job.claimed_by}</span> : null}
        </div>
      ),
    },
    {
      id: "duration",
      header: "Duration",
      numeric: true,
      sortValue: (job) => jobDuration(job, now) ?? -1,
      cell: (job) => formatDuration(jobDuration(job, now)),
    },
  ];
}

/** Hover actions of a run row: copy the id; cancel an active run from CAN_MANAGE_RUN. */
export function runActions(job: Job) {
  return (
    <>
      <CopyButton value={job.id} label="Copy run id" />
      {isActive(job) && holdsAtLeast(job, "CAN_MANAGE_RUN") ? <CancelRun job={job} compact /> : null}
    </>
  );
}
