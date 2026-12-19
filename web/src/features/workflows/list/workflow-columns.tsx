"use client";

import { Pause, Play } from "lucide-react";
import Link from "next/link";
import { Button, StatusPill, useToast, type Column } from "@/components/kit";
import { CopyId, NameCell, PrincipalChip, RelativeTime } from "@/components/patterns";
import type { WorkflowSummary } from "@/lib/api/endpoints/workflows";
import { describeError } from "@/lib/api/errors";
import { useWorkflowAbilities } from "../access";
import { nextRunLine, statusProps, TRIGGER_LABEL } from "../model";
import { useSetPaused } from "../queries";
import { RecentRunsCell } from "./recent-runs-cell";

function Actions({ workflow, onRun }: { workflow: WorkflowSummary; onRun: (id: string) => void }) {
  const can = useWorkflowAbilities(workflow);
  const pause = useSetPaused();
  const { toast } = useToast();
  const pausable = workflow.trigger_kind !== "manual";
  return (
    <>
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
    </>
  );
}

export function workflowActions(workflow: WorkflowSummary, onRun: (id: string) => void) {
  return <Actions workflow={workflow} onRun={onRun} />;
}

/** Columns of the workflows list (four plus hover actions; only Name wraps). */
export function workflowColumns(root: string): Column<WorkflowSummary>[] {
  return [
    {
      id: "name",
      header: "Name",
      flex: true,
      sortValue: (w) => w.name.toLowerCase(),
      cell: (w) => {
        const next = w.trigger_kind !== "manual" ? nextRunLine(w.next_run_at, w.paused) : null;
        return (
          <NameCell
            name={w.name}
            href={`${root}/workflows/${w.id}`}
            secondary={
              <>
                <span>{TRIGGER_LABEL[w.trigger_kind]}</span>
                {next ? <span>{next}</span> : null}
                <CopyId value={w.id} short={8} label="Copy workflow id" />
              </>
            }
          />
        );
      },
      flags: (w) => (w.paused ? ["paused"] : []),
    },
    {
      id: "recent",
      header: "Recent runs",
      hideBelow: "sm",
      cell: (w) => <RecentRunsCell workflow={w} />,
    },
    {
      id: "last_run",
      header: "Last run",
      sortValue: (w) => w.last_run?.created_at ?? 0,
      cell: (w) =>
        w.last_run ? (
          <Link href={`${root}/workflows/${w.id}/runs/${w.last_run.run_id}`} className="flex flex-col items-start gap-0.5" onClick={(event) => event.stopPropagation()}>
            <StatusPill {...statusProps(w.last_run.state)} />
            <RelativeTime ms={w.last_run.created_at} className="text-[11px] text-muted tabular-nums" />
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
        <div className="flex flex-col gap-0.5">
          <PrincipalChip name={w.owner} />
          {w.run_as && w.run_as !== w.owner ? <span className="text-[11px] text-muted">
              runs as <span className="font-mono">{w.run_as}</span>
            </span> : null}
        </div>
      ),
    },
  ];
}
