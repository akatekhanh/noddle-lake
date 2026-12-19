"use client";

import { Sparkline, StatTile } from "@/components/kit";
import { RelativeTime } from "@/components/patterns";
import type { Workflow, WorkflowRun } from "@/lib/api/endpoints/workflows";
import { formatDuration, formatPercent } from "@/lib/format";
import { nextRunLine, runDuration } from "../model";
import { useWorkflowRuns } from "../queries";

const FINISHED = new Set(["succeeded", "failed", "cancelled"]);

function median(values: number[]): number | null {
  if (values.length === 0) return null;
  const sorted = [...values].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return sorted.length % 2 ? sorted[mid]! : (sorted[mid - 1]! + sorted[mid]!) / 2;
}

/** Summary of the runs the API returned (newest first): success rate, p50 duration with a trend, last and next run. */
export function runStats(runs: WorkflowRun[], now: number) {
  const finished = runs.filter((r) => FINISHED.has(r.state));
  const succeeded = finished.filter((r) => r.state === "succeeded").length;
  const failed = finished.filter((r) => r.state === "failed").length;
  const durations = runs
    .slice()
    .reverse()
    .map((r) => (FINISHED.has(r.state) ? runDuration(r, now) : null));
  return {
    total: runs.length,
    finished: finished.length,
    succeeded,
    failed,
    p50: median(durations.filter((d): d is number => d !== null)),
    durations,
  };
}

/** KPI row of a workflow's detail page, from listWorkflowRuns (already polled by the Runs tab). */
export function WorkflowStats({ workflow }: { workflow: Workflow }) {
  const runs = useWorkflowRuns(workflow.id);
  const now = runs.dataUpdatedAt;
  const stats = runs.data ? runStats(runs.data, now) : null;
  const last = runs.data?.[0];
  const loading = !runs.data && !runs.error;
  const next = workflow.trigger?.kind && workflow.trigger.kind !== "manual" ? nextRunLine(workflow.next_run_at, workflow.paused) : null;
  return (
    <div className="mb-4 grid grid-cols-2 gap-2 lg:grid-cols-4">
      <StatTile
        label="Success rate"
        loading={loading}
        value={stats && stats.finished > 0 ? formatPercent(stats.succeeded, stats.finished) : "-"}
        hint={stats ? `${stats.succeeded} of ${stats.finished} finished runs` : undefined}
      />
      <StatTile label="Failed runs" loading={loading} value={stats?.failed ?? "-"} alert={(stats?.failed ?? 0) > 0} hint={stats ? `of ${stats.total} loaded` : undefined} />
      <StatTile
        label="Median duration"
        loading={loading}
        value={formatDuration(stats?.p50)}
        trend={stats && stats.durations.some((d) => d !== null) ? <Sparkline aria-label={`Duration of the last ${stats.durations.length} runs`} values={stats.durations} width={120} /> : null}
      />
      <StatTile
        label="Last run"
        loading={loading}
        value={last ? <RelativeTime ms={last.created_at} /> : "Never"}
        hint={next ?? (workflow.trigger?.kind === "manual" || !workflow.trigger ? "Started by hand" : undefined)}
      />
    </div>
  );
}
