"use client";

import { Ban, ExternalLink, Play, Wrench, Workflow as WorkflowIcon } from "lucide-react";
import { useRouter } from "next/navigation";
import { useState } from "react";
import {
  Button,
  Card,
  ConfirmDialog,
  DataTable,
  EmptyState,
  PageBody,
  PageHeader,
  Skeleton,
  StatusPill,
  useToast,
  type Column,
} from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { QueryFailure } from "@/features/catalog/shared/query-state";
import { RunSlideOver } from "@/features/jobs/run/run-slide-over";
import type { TaskRun, Workflow, WorkflowRun } from "@/lib/api/endpoints/workflows";
import { CopyId, PrincipalChip, RelativeTime } from "@/components/patterns";
import { formatDuration } from "@/lib/format";
import { useUrlState } from "@/lib/url-state";
import { useWorkflowAbilities } from "../access";
import { topologicalOrder } from "../dag";
import { DagGraph } from "../graph/dag-graph";
import { canRepair, isRunActive, runDuration, shortRunId, statusProps, TASK_KIND_LABEL, TRIGGER_LABEL } from "../model";
import { useCancelWorkflowRun, useWorkflow, useWorkflowRun } from "../queries";
import { RunNowDialog } from "../shared/run-now-dialog";
import { RepairDialog } from "./repair-dialog";

type Props = { workflowId: string; runId: string };

function CancelRun({ workflow, run }: { workflow: Workflow; run: WorkflowRun }) {
  const [open, setOpen] = useState(false);
  const cancel = useCancelWorkflowRun(workflow.id, run.run_id);
  const { toast } = useToast();
  return (
    <>
      <Button variant="destructive" icon={Ban} onClick={() => setOpen(true)}>
        Cancel run
      </Button>
      <ConfirmDialog
        open={open}
        onOpenChange={(next) => {
          if (!next) cancel.reset();
          setOpen(next);
        }}
        title="Cancel this run?"
        description="Its queued and running tasks are cancelled and downstream tasks do not start. Work a task already committed stays committed. You can repair the run later."
        confirmLabel="Cancel run"
        pending={cancel.isPending}
        error={cancel.error}
        onConfirm={() =>
          cancel.mutate(undefined, {
            onSuccess: () => {
              toast({ title: "Run cancelled." });
              setOpen(false);
            },
          })
        }
      />
    </>
  );
}

function TaskRuns({ workflow, run, now, selected, onOpenJob }: { workflow: Workflow; run: WorkflowRun; now: number; selected: string | null; onOpenJob: (id: string) => void }) {
  const kinds = new Map(workflow.tasks.map((t) => [t.key, t.kind]));
  const order = topologicalOrder(workflow.tasks);
  const rows = [...(run.tasks ?? [])].sort((a, b) => order.indexOf(a.task_key) - order.indexOf(b.task_key));
  const columns: Column<TaskRun>[] = [
    {
      id: "task",
      header: "Task",
      cell: (t) => <span className={t.task_key === selected ? "font-mono text-xs font-semibold text-ink underline" : "font-mono text-xs font-medium text-ink"}>{t.task_key}</span>,
      flags: (t) => [kinds.has(t.task_key) ? TASK_KIND_LABEL[kinds.get(t.task_key)!] : "removed task"],
    },
    {
      id: "state",
      header: "State",
      // On phones the duration sits under the pill so the Job column still fits 390 px.
      cell: (t) => (
        <div className="flex flex-col items-start gap-0.5">
          <StatusPill {...statusProps(t.state)} />
          <span className="text-[11px] text-muted tabular-nums sm:hidden">{formatDuration(runDuration(t, now))}</span>
        </div>
      ),
    },
    { id: "attempt", header: "Attempt", numeric: true, hideBelow: "sm", cell: (t) => t.attempt },
    { id: "duration", header: "Duration", numeric: true, hideBelow: "sm", cell: (t) => formatDuration(runDuration(t, now)) },
    { id: "error", header: "Error", flex: true, cell: (t) => (t.error ? <span className="text-xs break-words text-foreground">{t.error}</span> : <span className="text-xs text-muted">-</span>) },
    {
      id: "job",
      header: "Job",
      cell: (t) =>
        t.job_id ? (
          <Button size="sm" variant="ghost" icon={ExternalLink} aria-label={`Open the job of ${t.task_key}`} onClick={() => onOpenJob(t.job_id!)}>
            Job
          </Button>
        ) : (
          <span className="text-xs text-muted">Not started</span>
        ),
    },
  ];
  return (
    <DataTable
      aria-label="Task runs"
      urlPrefix="tasks_"
      columns={columns}
      rows={rows}
      rowKey={(t) => t.task_key}
      empty={<EmptyState kind="no-data" compact title="No task runs" description="A skipped run starts no tasks." />}
    />
  );
}

function Detail({ workflow, run, now }: { workflow: Workflow; run: WorkflowRun; now: number }) {
  const { root } = useWorkspaceRoute();
  const router = useRouter();
  const { get, patch } = useUrlState();
  const can = useWorkflowAbilities(workflow);
  const [repairing, setRepairing] = useState(false);
  const [running, setRunning] = useState(false);
  const selected = get("task");
  const taskRuns = new Map((run.tasks ?? []).map((t) => [t.task_key, t]));
  const workflowHref = `${root}/workflows/${workflow.id}`;
  const parameters = Object.entries(run.parameters ?? {});

  return (
    <PageBody>
      <PageHeader
        title={`Run ${shortRunId(run.run_id)}`}
        icon={WorkflowIcon}
        breadcrumbs={[
          { label: "Workflows", href: `${root}/workflows` },
          { label: workflow.name, href: workflowHref },
          { label: `Run ${shortRunId(run.run_id)}`, mono: true },
        ]}
        badges={<StatusPill {...statusProps(run.state)} size="md" />}
        facts={[
          { label: "Trigger", value: TRIGGER_LABEL[run.trigger] },
          { label: "Attempt", value: `Repair attempt ${run.attempt}`, hidden: run.attempt <= 1 },
          { label: "Started", value: <RelativeTime ms={run.started_at ?? run.created_at} /> },
          { label: "Duration", value: formatDuration(runDuration(run, now)) },
          { label: "Runs as", value: <PrincipalChip name={run.run_as ?? workflow.run_as} /> },
          { label: "Run id", value: <CopyId value={run.run_id} short={8} label="Copy run id" /> },
        ]}
        actions={
          can.run ? (
            <>
              {isRunActive(run) ? <CancelRun workflow={workflow} run={run} /> : null}
              {canRepair(run) ? (
                <Button icon={Wrench} onClick={() => setRepairing(true)}>
                  Repair run
                </Button>
              ) : null}
              <Button variant="primary" icon={Play} onClick={() => setRunning(true)}>
                Run now
              </Button>
            </>
          ) : null
        }
      />
      <div className="flex flex-col gap-4">
        {parameters.length > 0 ? (
          <p className="font-mono text-xs text-muted">
            {parameters.map(([k, v]) => `${k}=${v}`).join("  ")}
          </p>
        ) : null}
        <Card title="Task graph" description="Each task in its state for this run; open a task to see its job.">
          <DagGraph
            aria-label="Run graph"
            tasks={workflow.tasks}
            selected={selected}
            describe={(key) => {
              const task = taskRuns.get(key);
              const subtitle = task ? formatDuration(runDuration(task, now)) : "Not in this run";
              return { subtitle, state: task?.state, note: task && task.attempt > 1 ? `attempt ${task.attempt}` : undefined };
            }}
            onSelect={(key) => {
              const job = taskRuns.get(key)?.job_id;
              patch({ task: key, job: job ?? null }, "push");
            }}
          />
        </Card>
        <Card flush>
          <TaskRuns workflow={workflow} run={run} now={now} selected={selected} onOpenJob={(job) => patch({ job }, "push")} />
        </Card>
      </div>
      <RepairDialog workflow={workflow} run={run} open={repairing} onClose={() => setRepairing(false)} />
      <RunNowDialog
        workflowId={running ? workflow.id : null}
        onClose={() => setRunning(false)}
        onStarted={(started) => started.state !== "skipped" && router.push(`${workflowHref}/runs/${started.run_id}`)}
      />
      <RunSlideOver id={get("job")} onClose={() => patch({ job: null, runtab: null })} />
    </PageBody>
  );
}

/**
 * /w/<workspace>/workflows/<id>/runs/<runId>: the run's DAG coloured by task
 * state, its task runs (each a job, opened in the Jobs slide-over via ?job=),
 * and Cancel / Repair / Run now for CAN_MANAGE_RUN. Polls while active.
 */
export function RunDetail({ workflowId, runId }: Props) {
  const workflow = useWorkflow(workflowId);
  const run = useWorkflowRun(workflowId, runId);
  const error = workflow.error ?? run.error;
  if (workflow.data && run.data) return <Detail workflow={workflow.data} run={run.data} now={run.dataUpdatedAt} />;
  return (
    <PageBody>
      {error ? (
        <QueryFailure error={error} onRetry={() => void (workflow.error ? workflow.refetch() : run.refetch())} what="run" privilege="CAN_VIEW" securable="this workflow" />
      ) : (
        <div className="flex flex-col gap-2">
          <Skeleton className="h-8 w-1/3" />
          <Skeleton className="h-48 w-full" />
        </div>
      )}
    </PageBody>
  );
}
