"use client";

import { useRouter } from "next/navigation";
import { Card, DataTable, EmptyState, ErrorBanner, Skeleton, StatusPill, type Column } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { Workflow, WorkflowRun } from "@/lib/api/endpoints/workflows";
import { formatDuration, formatTimestamp } from "@/lib/format";
import { runDuration, shortRunId, statusProps, TRIGGER_LABEL } from "../model";
import { useWorkflowRuns } from "../queries";
import { RunsMatrix } from "./runs-matrix";

/** Runs tab: the run matrix (runs x tasks) over the list of runs, newest first. */
export function RunsTab({ workflow }: { workflow: Workflow }) {
  const { root } = useWorkspaceRoute();
  const router = useRouter();
  const runs = useWorkflowRuns(workflow.id);
  const now = runs.dataUpdatedAt;
  const href = (run: WorkflowRun, task?: string) => `${root}/workflows/${workflow.id}/runs/${run.run_id}${task ? `?task=${encodeURIComponent(task)}` : ""}`;

  if (runs.error && !runs.data) return <ErrorBanner error={runs.error} onRetry={() => void runs.refetch()} />;
  if (!runs.data) return <Skeleton className="h-40 w-full" />;
  if (runs.data.length === 0) {
    return (
      <div className="rounded-lg border border-border bg-surface">
        <EmptyState kind="no-data" title="No runs yet" description="Runs appear here once the trigger fires or someone clicks Run now." />
      </div>
    );
  }

  const columns: Column<WorkflowRun>[] = [
    {
      id: "started",
      header: "Started",
      sortValue: (r) => r.created_at,
      cell: (r) => <span className="text-ink">{formatTimestamp(r.started_at ?? r.created_at)}</span>,
      flags: (r) => (r.attempt > 1 ? [`repair attempt ${r.attempt}`] : []),
    },
    { id: "state", header: "State", cell: (r) => <StatusPill {...statusProps(r.state)} /> },
    { id: "trigger", header: "Trigger", hideBelow: "sm", cell: (r) => TRIGGER_LABEL[r.trigger] },
    { id: "duration", header: "Duration", numeric: true, sortValue: (r) => runDuration(r, now) ?? -1, cell: (r) => formatDuration(runDuration(r, now)) },
    {
      id: "run",
      header: "Run",
      flex: true,
      cell: (r) => (
        <span className="font-mono text-xs text-muted">
          {shortRunId(r.run_id)}
          {r.parameters && Object.keys(r.parameters).length > 0
            ? `  ${Object.entries(r.parameters)
                .map(([k, v]) => `${k}=${v}`)
                .join(", ")}`
            : ""}
        </span>
      ),
    },
  ];

  return (
    <div className="flex flex-col gap-4">
      <Card title="Run matrix" description="Newest runs on the right; each cell is one task run. A bar's height is the run's duration.">
        <RunsMatrix tasks={workflow.tasks} runs={runs.data} runHref={href} now={now} />
      </Card>
      <Card flush>
        <DataTable
          aria-label="Runs"
          urlPrefix="runs_"
          columns={columns}
          rows={runs.data}
          rowKey={(r) => r.run_id}
          onRowClick={(r) => router.push(href(r))}
          defaultSort={{ id: "started", desc: true }}
          empty={null}
        />
      </Card>
    </div>
  );
}
