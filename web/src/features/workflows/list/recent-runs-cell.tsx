"use client";

import { RunStrip } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { WorkflowSummary } from "@/lib/api/endpoints/workflows";
import { RECENT_RUNS, useRecentWorkflowRuns } from "../queries";

/** Status strip of a workflow's newest runs, each bar linking to its run page. */
export function RecentRunsCell({ workflow }: { workflow: WorkflowSummary }) {
  const { root } = useWorkspaceRoute();
  const lastRun = workflow.last_run?.run_id ?? null;
  const runs = useRecentWorkflowRuns(workflow.id, lastRun);
  if (!lastRun) return <span className="text-[11px] text-muted">No runs</span>;
  if (runs.isError) return <span className="text-[11px] text-muted">-</span>;
  return (
    <RunStrip
      slots={RECENT_RUNS}
      runs={runs.data?.map((run) => ({
        id: run.run_id,
        status: run.state === "queued" ? "pending" : run.state === "skipped" ? "cancelled" : run.state,
        at: run.created_at,
        href: `${root}/workflows/${workflow.id}/runs/${run.run_id}`,
      }))}
    />
  );
}
