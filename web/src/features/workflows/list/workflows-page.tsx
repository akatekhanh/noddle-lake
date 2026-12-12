"use client";

import { Pause, Play, Plus, Workflow as WorkflowIcon } from "lucide-react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, Card, Chip, DataTable, EmptyState, PageBody, PageHeader, StatusPill, Toolbar, useToast, type Column } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { WorkflowSummary } from "@/lib/api/endpoints/workflows";
import { describeError } from "@/lib/api/errors";
import { formatRelative, includesText } from "@/lib/format";
import { useUrlState } from "@/lib/url-state";
import { useWorkflowAbilities } from "../access";
import { nextRunLine, statusProps, TRIGGER_LABEL } from "../model";
import { useSetPaused, useWorkflows } from "../queries";
import { RunNowDialog } from "../shared/run-now-dialog";

const linkClass = "inline-flex h-8 items-center gap-1.5 rounded-md bg-accent px-3 text-[13px] font-medium text-surface hover:bg-accent-strong active:bg-accent-strong";

function RowActions({ workflow, onRun }: { workflow: WorkflowSummary; onRun: (id: string) => void }) {
  const can = useWorkflowAbilities(workflow);
  const pause = useSetPaused();
  const { toast } = useToast();
  const pausable = workflow.trigger_kind !== "manual";
  return (
    <div className="flex items-center justify-end gap-1" onClick={(event) => event.stopPropagation()}>
      {can.run ? (
        <Button size="sm" icon={Play} onClick={() => onRun(workflow.id)} aria-label={`Run ${workflow.name} now`}>
          Run now
        </Button>
      ) : null}
      {can.edit && pausable ? (
        <Button
          size="sm"
          variant="ghost"
          icon={workflow.paused ? Play : Pause}
          loading={pause.isPending}
          aria-label={`${workflow.paused ? "Resume" : "Pause"} ${workflow.name}`}
          onClick={() =>
            pause.mutate(
              { id: workflow.id, paused: !workflow.paused },
              {
                onSuccess: (saved) => toast({ title: saved.paused ? `Paused ${saved.name}.` : `Resumed ${saved.name}; a missed schedule runs once.` }),
                onError: (error) => toast({ title: "Could not change the trigger.", description: describeError(error).detail, tone: "error" }),
              },
            )
          }
        >
          {workflow.paused ? "Resume" : "Pause"}
        </Button>
      ) : null}
    </div>
  );
}

/**
 * /w/<workspace>/workflows: the workflows the caller may view, with trigger,
 * last run and quick actions (Run now from CAN_MANAGE_RUN, pause/resume from
 * CAN_MANAGE). Lists poll while a last run is active.
 */
export function WorkflowsPage() {
  const { root } = useWorkspaceRoute();
  const router = useRouter();
  const { get, patch } = useUrlState();
  const [running, setRunning] = useState<string | null>(null);
  const workflows = useWorkflows();
  const filter = get("q") ?? "";
  const now = workflows.dataUpdatedAt;
  const rows = workflows.data?.filter((w) => filter === "" || includesText(w.name, filter) || includesText(w.owner, filter));
  const create = (
    <Link href={`${root}/workflows/new`} className={linkClass}>
      <Plus aria-hidden className="size-3.5" />
      Create workflow
    </Link>
  );

  const columns: Column<WorkflowSummary>[] = [
    {
      id: "name",
      header: "Name",
      sortValue: (w) => w.name.toLowerCase(),
      cell: (w) => (
        <Link href={`${root}/workflows/${w.id}`} className="font-medium text-ink hover:text-accent hover:underline" onClick={(event) => event.stopPropagation()}>
          {w.name}
        </Link>
      ),
      flags: (w) => (w.paused ? ["paused"] : []),
    },
    {
      id: "trigger",
      header: "Trigger",
      flex: true,
      cell: (w) => (
        <div className="flex flex-col">
          <span>{TRIGGER_LABEL[w.trigger_kind]}</span>
          {w.trigger_kind !== "manual" && nextRunLine(w.next_run_at, w.paused) ? <span className="text-xs text-muted">{nextRunLine(w.next_run_at, w.paused)}</span> : null}
        </div>
      ),
    },
    {
      id: "last_run",
      header: "Last run",
      sortValue: (w) => w.last_run?.created_at ?? 0,
      cell: (w) =>
        w.last_run ? (
          <Link href={`${root}/workflows/${w.id}/runs/${w.last_run.run_id}`} className="flex items-center gap-2" onClick={(event) => event.stopPropagation()}>
            <StatusPill {...statusProps(w.last_run.state)} />
            <span className="text-xs text-muted">{formatRelative(w.last_run.created_at, now)}</span>
          </Link>
        ) : (
          <span className="text-xs text-muted">Never run</span>
        ),
    },
    {
      id: "owner",
      header: "Owner",
      hideBelow: "md",
      sortValue: (w) => w.owner,
      cell: (w) => (
        <div className="flex flex-col">
          <span>{w.owner}</span>
          {w.run_as && w.run_as !== w.owner ? (
            <span className="flex items-center gap-1 text-xs text-muted">
              runs as <Chip mono>{w.run_as}</Chip>
            </span>
          ) : null}
        </div>
      ),
    },
    { id: "actions", header: "", cell: (w) => <RowActions workflow={w} onRun={setRunning} /> },
  ];

  return (
    <PageBody>
      <PageHeader
        title="Workflows"
        icon={WorkflowIcon}
        description="Tasks chained into a DAG, started by hand, on a schedule or when a table changes. Every task runs as the workflow's run-as principal."
        actions={create}
      />
      <Toolbar search={{ value: filter, onChange: (value) => patch({ q: value, page: null }), placeholder: "Filter by name or owner" }} />
      <Card flush>
        <DataTable
          aria-label="Workflows"
          columns={columns}
          rows={rows}
          rowKey={(w) => w.id}
          error={workflows.error}
          onRetry={() => void workflows.refetch()}
          onRowClick={(w) => router.push(`${root}/workflows/${w.id}`)}
          defaultSort={{ id: "name", desc: false }}
          empty={
            filter ? (
              <EmptyState kind="no-matches" compact description="No workflow name or owner matches the filter." />
            ) : (
              <EmptyState kind="no-data" title="No workflows" description="Create a workflow to chain SQL and refresh tasks on a schedule." action={create} />
            )
          }
        />
      </Card>
      <RunNowDialog workflowId={running} onClose={() => setRunning(null)} />
    </PageBody>
  );
}
