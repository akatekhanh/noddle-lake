"use client";

import { useState } from "react";
import { Button, Chip, Dialog, ErrorBanner, StatusPill, useToast } from "@/components/kit";
import type { Workflow, WorkflowRun } from "@/lib/api/endpoints/workflows";
import { defaultRepairSelection, repairPlan, topologicalOrder } from "../dag";
import { statusProps } from "../model";
import { useRepairWorkflowRun } from "../queries";

type Props = { workflow: Workflow; run: WorkflowRun; open: boolean; onClose: () => void };

function RepairForm({ workflow, run, onClose }: Omit<Props, "open">) {
  const [selected, setSelected] = useState<string[]>(() => defaultRepairSelection(run.tasks ?? []));
  const repair = useRepairWorkflowRun(workflow.id, run.run_id);
  const { toast } = useToast();
  const plan = repairPlan(workflow.tasks, selected);
  const stateOf = new Map((run.tasks ?? []).map((t) => [t.task_key, t.state]));
  const order = topologicalOrder(workflow.tasks).filter((key) => stateOf.has(key));

  const toggle = (key: string, on: boolean) => setSelected((current) => (on ? [...current, key] : current.filter((k) => k !== key)));

  return (
    <Dialog
      open
      onOpenChange={(open) => !open && onClose()}
      title="Repair this run"
      description={`Attempt ${run.attempt + 1} of the same run, with the same parameters, as ${run.run_as ?? workflow.run_as ?? "the run-as principal"}.`}
      dismissible={!repair.isPending}
      footer={
        <>
          <Button onClick={onClose} disabled={repair.isPending}>
            Cancel
          </Button>
          <Button
            variant="primary"
            loading={repair.isPending}
            disabled={plan.rerun.length === 0}
            onClick={() =>
              repair.mutate(plan.selected, {
                onSuccess: () => {
                  toast({ title: `Repair started; ${plan.rerun.length} ${plan.rerun.length === 1 ? "task re-runs" : "tasks re-run"}.` });
                  onClose();
                },
              })
            }
          >
            Repair {plan.rerun.length > 0 ? `${plan.rerun.length} ${plan.rerun.length === 1 ? "task" : "tasks"}` : ""}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3 text-[13px]">
        <fieldset className="flex flex-col gap-1.5">
          <legend className="mb-1 text-xs font-medium text-foreground">Tasks to re-run</legend>
          {order.map((key) => (
            <label key={key} className="flex items-center justify-between gap-2">
              <span className="flex items-center gap-2">
                <input type="checkbox" className="size-3.5 accent-accent" checked={selected.includes(key)} onChange={(event) => toggle(key, event.target.checked)} />
                <span className="font-mono text-xs">{key}</span>
              </span>
              <StatusPill {...statusProps(stateOf.get(key)!)} />
            </label>
          ))}
        </fieldset>
        <div aria-live="polite" className="rounded-md border border-border bg-subtle px-3 py-2 text-xs">
          {plan.rerun.length === 0 ? (
            <p className="text-muted">Pick at least one task.</p>
          ) : (
            <>
              <p className="font-medium text-ink">Downstream tasks that also re-run</p>
              {plan.downstream.length === 0 ? (
                <p className="text-muted">None; nothing depends on the picked tasks.</p>
              ) : (
                <div className="mt-1 flex flex-wrap gap-1" aria-label="Downstream tasks">
                  {plan.downstream.map((key) => (
                    <Chip key={key} tone="outline" mono>
                      {key}
                    </Chip>
                  ))}
                </div>
              )}
            </>
          )}
        </div>
        {repair.error ? <ErrorBanner error={repair.error} /> : null}
      </div>
    </Dialog>
  );
}

/** Repair (CAN_MANAGE_RUN): pick tasks (default the failed and cancelled ones); their downstream tasks re-run too. */
export function RepairDialog({ open, ...props }: Props) {
  return open ? <RepairForm key={`${props.run.run_id}-${props.run.attempt}`} {...props} /> : null;
}
