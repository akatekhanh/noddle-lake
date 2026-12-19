"use client";

import { useRouter } from "next/navigation";
import { Card, DataTable, EmptyState, ErrorBanner, Skeleton, StatusPill, type Column } from "@/components/kit";
import { CopyId, FilterChips, ListEmpty, RelativeTime } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { Workflow, WorkflowRun, WorkflowRunState } from "@/lib/api/endpoints/workflows";
import { countBy, formatDuration } from "@/lib/format";
import { useUrlState } from "@/lib/url-state";
import { RUN_STATES, runDuration, stateLabel, statusProps, TRIGGER_LABEL } from "../model";
import { useWorkflowRuns } from "../queries";
import { RunsMatrix } from "./runs-matrix";

/** Runs tab: the run matrix (runs x tasks) over the list of runs, newest first. */
export function RunsTab({ workflow }: { workflow: Workflow }) {
  const { root } = useWorkspaceRoute();
  const router = useRouter();
  const runs = useWorkflowRuns(workflow.id);
  const { get, patch } = useUrlState();
  const stateFilter = RUN_STATES.find((s) => s === get("runstate")) ?? null;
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
      cell: (r) => <RelativeTime ms={r.started_at ?? r.created_at} className="text-ink tabular-nums" />,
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
        <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5">
          <CopyId value={r.run_id} short={8} label="Copy run id" />
          {r.run_as ? <span className="text-[11px] text-muted">as {r.run_as}</span> : null}
          {r.parameters && Object.keys(r.parameters).length > 0 ? (
            <span className="font-mono text-[11px] break-all text-muted">
              {Object.entries(r.parameters)
                .map(([k, v]) => `${k}=${v}`)
                .join(", ")}
            </span>
          ) : null}
        </div>
      ),
    },
  ];

  const counts = countBy(runs.data, (r) => r.state);
  const rows = stateFilter ? runs.data.filter((r) => r.state === stateFilter) : runs.data;
  return (
    <div className="flex flex-col gap-4">
      <Card title="Run matrix" description="Newest runs on the right; each cell is one task run. A bar's height is the run's duration.">
        <RunsMatrix tasks={workflow.tasks} runs={runs.data} runHref={href} now={now} />
      </Card>
      <FilterChips<WorkflowRunState>
        aria-label="Run state"
        value={stateFilter}
        onChange={(next) => patch({ runstate: next, runs_page: null })}
        options={RUN_STATES.filter((s) => counts[s]).map((s) => ({ value: s, label: stateLabel(s), count: counts[s] }))}
      />
      <Card flush>
        <DataTable
          aria-label="Runs"
          density="compact"
          urlPrefix="runs_"
          columns={columns}
          rows={rows}
          rowKey={(r) => r.run_id}
          onRowClick={(r) => router.push(href(r))}
          defaultSort={{ id: "started", desc: true }}
          empty={<ListEmpty filtered noun="runs" onClear={() => patch({ runstate: null })} />}
        />
      </Card>
    </div>
  );
}
