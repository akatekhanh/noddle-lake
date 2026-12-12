"use client";

import { useState } from "react";
import { Button, Field, Input, Select, SlideOver } from "@/components/kit";
import type { WorkflowParameter, WorkflowRunIf, WorkflowTask, WorkflowTaskKind } from "@/lib/api/endpoints/workflows";
import { RUN_IF, RUN_IF_LABEL, TASK_KIND_LABEL, TASK_KINDS } from "../model";
import { useJobPoolComputes } from "../queries";
import { validateTask, type TaskErrors } from "./draft";
import { TaskTarget } from "./task-target";

type Props = {
  /** The task being edited, or a new one; null closes the panel. */
  editing: { task: WorkflowTask; originalKey: string | null } | null;
  /** The draft's tasks (the edited one included under its original key). */
  tasks: readonly WorkflowTask[];
  parameters: readonly WorkflowParameter[];
  workflowId: string | null;
  onApply: (task: WorkflowTask, originalKey: string | null) => void;
  onClose: () => void;
};

const DEFAULT_COMPUTE = "__default";

function DependsOn({ task, candidates, error, onChange }: {
  task: WorkflowTask;
  candidates: string[];
  error?: string;
  onChange: (depends: string[]) => void;
}) {
  const selected = task.depends_on ?? [];
  return (
    <fieldset className="flex flex-col gap-1" aria-describedby={error ? "task-depends-error" : undefined}>
      <legend className="mb-1 text-xs font-medium text-foreground">Depends on</legend>
      {candidates.length === 0 ? (
        <p className="text-xs text-muted">No other tasks yet; this task starts first.</p>
      ) : (
        <div className="flex flex-wrap gap-x-4 gap-y-1.5">
          {candidates.map((key) => (
            <label key={key} className="flex items-center gap-1.5 text-[13px] text-foreground">
              <input
                type="checkbox"
                className="size-3.5 accent-accent"
                checked={selected.includes(key)}
                onChange={(event) => onChange(event.target.checked ? [...selected, key] : selected.filter((d) => d !== key))}
              />
              <span className="font-mono text-xs">{key}</span>
            </label>
          ))}
        </div>
      )}
      {error ? (
        <p id="task-depends-error" role="alert" className="text-xs text-destructive">
          {error}
        </p>
      ) : null}
    </fieldset>
  );
}

function NumberField({ id, label, value, hint, onChange }: { id: string; label: string; value: number | undefined; hint?: string; onChange: (n: number) => void }) {
  return (
    <Field id={id} label={label} hint={hint}>
      <Input id={id} type="number" min={0} step={1} inputMode="numeric" value={value ?? 0} onChange={(event) => onChange(event.target.valueAsNumber)} />
    </Field>
  );
}

function TaskFields({ initial, originalKey, tasks, parameters, workflowId, onApply, onClose }: Omit<Props, "editing"> & {
  initial: WorkflowTask;
  originalKey: string | null;
}) {
  const [task, setTask] = useState<WorkflowTask>(initial);
  const [submitted, setSubmitted] = useState(false);
  const computes = useJobPoolComputes();
  const others = tasks.filter((t) => t.key !== originalKey);
  const errors: TaskErrors = validateTask(task, others);
  // The cycle error shows as soon as a dependency closes one; the rest after Apply.
  const shown: TaskErrors = submitted ? errors : { depends_on: errors.depends_on };
  const patch = (next: Partial<WorkflowTask>) => setTask((current) => ({ ...current, ...next }));
  const computeOptions = [
    { value: DEFAULT_COMPUTE, label: "Workspace default compute" },
    ...(computes.data ?? []).map((c) => ({ value: c.id, label: `${c.name} (${c.engine}, ${c.size ?? c.run_mode})` })),
  ];

  const apply = () => {
    setSubmitted(true);
    if (Object.keys(errors).length === 0) onApply(task, originalKey);
  };

  return (
    <form
      className="flex flex-col gap-4"
      onSubmit={(event) => {
        event.preventDefault();
        apply();
      }}
    >
      <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
        <Field id="task-key" label="Key" error={shown.key} hint="Unique in the workflow; lowercase, digits, _ and -.">
          <Input id="task-key" autoComplete="off" value={task.key} onChange={(event) => patch({ key: event.target.value })} aria-invalid={shown.key ? true : undefined} />
        </Field>
        <Field id="task-kind" label="Kind">
          <Select
            id="task-kind"
            aria-label="Kind"
            value={task.kind}
            onValueChange={(kind) => patch({ kind: kind as WorkflowTaskKind, target_id: undefined })}
            options={TASK_KINDS.map((k) => ({ value: k, label: TASK_KIND_LABEL[k] }))}
          />
        </Field>
      </div>
      <DependsOn task={task} candidates={others.map((t) => t.key)} error={shown.depends_on} onChange={(depends_on) => patch({ depends_on })} />
      <Field id="task-run-if" label="Runs when" hint={(task.depends_on ?? []).length === 0 ? "Applies once the task depends on another." : undefined}>
        <Select
          id="task-run-if"
          aria-label="Runs when"
          value={task.run_if ?? "all_succeeded"}
          disabled={(task.depends_on ?? []).length === 0}
          onValueChange={(run_if) => patch({ run_if: run_if as WorkflowRunIf })}
          options={RUN_IF.map((r) => ({ value: r, label: RUN_IF_LABEL[r] }))}
        />
      </Field>
      <Field id="task-compute" label="Compute" hint="A job pool you can use; the run-as principal needs CAN_USE on it.">
        <Select
          id="task-compute"
          aria-label="Compute"
          value={task.compute_id ?? DEFAULT_COMPUTE}
          onValueChange={(value) => patch({ compute_id: value === DEFAULT_COMPUTE ? null : value })}
          options={computeOptions}
        />
      </Field>
      <TaskTarget task={task} onChange={patch} errors={shown} parameters={parameters} workflowId={workflowId} />
      <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
        <NumberField id="task-retries" label="Max retries" value={task.max_retries} onChange={(max_retries) => patch({ max_retries })} />
        <NumberField id="task-retry-delay" label="Retry delay (s)" value={task.retry_delay_seconds} onChange={(retry_delay_seconds) => patch({ retry_delay_seconds })} />
        <NumberField id="task-timeout" label="Timeout (s)" value={task.timeout_seconds} hint="0 = none." onChange={(timeout_seconds) => patch({ timeout_seconds })} />
      </div>
      {shown.numbers ? (
        <p role="alert" className="text-xs text-destructive">
          {shown.numbers}
        </p>
      ) : null}
      <div className="flex justify-end gap-2 border-t border-border pt-3">
        <Button onClick={onClose}>Cancel</Button>
        <Button variant="primary" type="submit">
          {originalKey === null ? "Add task" : "Apply"}
        </Button>
      </div>
    </form>
  );
}

/** Task editor in a right slide-over: key, kind, dependencies, compute, what it runs, retries. */
export function TaskForm({ editing, ...props }: Props) {
  return (
    <SlideOver
      open={editing !== null}
      onOpenChange={(open) => !open && props.onClose()}
      title={editing?.originalKey ? `Task ${editing.originalKey}` : "New task"}
      subtitle="Changes apply to the draft; save the workflow to keep them."
      dirty
      expandable
    >
      {editing ? <TaskFields key={editing.originalKey ?? "new"} initial={editing.task} originalKey={editing.originalKey} {...props} /> : null}
    </SlideOver>
  );
}
