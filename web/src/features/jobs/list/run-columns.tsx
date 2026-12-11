import { StatusPill, type Column } from "@/components/kit";
import { formatDuration, formatTimestamp } from "@/lib/format";
import type { Job } from "@/lib/api/types";
import { jobDuration, kindLabel, runSummary, shortId } from "../job-format";

/** Columns of the runs table (six at most; only "Run" wraps). */
export function runColumns(me: string, now: number): Column<Job>[] {
  return [
    {
      id: "run",
      header: "Run",
      flex: true,
      sortValue: (job) => job.kind,
      cell: (job) => {
        const what = runSummary(job);
        return (
          <div className="min-w-0">
            <span className="font-medium text-ink">{kindLabel(job.kind)}</span>{" "}
            <span className="font-mono text-[11px] text-muted">{shortId(job.id)}</span>
            {what ? <div className="font-mono text-[11px] break-all text-muted">{what}</div> : null}
          </div>
        );
      },
    },
    { id: "state", header: "State", sortValue: (job) => job.status, cell: (job) => <StatusPill status={job.status} /> },
    {
      id: "attempts",
      header: "Attempts",
      numeric: true,
      sortValue: (job) => job.attempt,
      cell: (job) => `${job.attempt}/${job.max_attempts}`,
    },
    {
      id: "run_as",
      header: "Run as",
      hideBelow: "sm",
      sortValue: (job) => job.run_as ?? "",
      cell: (job) => (job.run_as === me ? <span className="text-ink">you</span> : (job.run_as ?? "-")),
    },
    {
      id: "created",
      header: "Created",
      hideBelow: "md",
      sortValue: (job) => job.created_at,
      cell: (job) => <span className="tabular-nums">{formatTimestamp(job.created_at)}</span>,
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
