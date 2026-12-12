"use client";

import { Pencil, Plus, Trash2 } from "lucide-react";
import { Button, Card, Chip, EmptyState } from "@/components/kit";
import type { WorkflowTask } from "@/lib/api/endpoints/workflows";
import { DagGraph } from "../graph/dag-graph";
import { RUN_IF_LABEL, TASK_KIND_LABEL } from "../model";

type Props = {
  tasks: WorkflowTask[];
  errors?: string[];
  onAdd: () => void;
  onEdit: (key: string) => void;
  onRemove: (key: string) => void;
};

/** One line on what a task runs, for lists and graph nodes. */
export function taskSubtitle(task: WorkflowTask): string {
  const retries = task.max_retries ? `, ${task.max_retries} ${task.max_retries === 1 ? "retry" : "retries"}` : "";
  return `${TASK_KIND_LABEL[task.kind]}${retries}`;
}

/** The draft's tasks: the DAG on top, the list below; a task opens in the task slide-over. */
export function TasksCard({ tasks, errors, onAdd, onEdit, onRemove }: Props) {
  const byKey = new Map(tasks.map((t) => [t.key, t]));
  return (
    <Card
      title="Tasks"
      description="Each task runs as a job on a compute, as the workflow's run-as principal, once its dependencies allow."
      actions={
        <Button size="sm" variant="primary" icon={Plus} onClick={onAdd}>
          Add task
        </Button>
      }
    >
      {tasks.length === 0 ? (
        <EmptyState kind="no-data" compact title="No tasks" description="Add the first task; later ones can depend on it." />
      ) : (
        <div className="flex flex-col gap-3">
          <DagGraph
            aria-label="Task graph"
            tasks={tasks}
            describe={(key) => {
              const task = byKey.get(key)!;
              return { subtitle: taskSubtitle(task), note: task.run_if && task.run_if !== "all_succeeded" ? task.run_if.replaceAll("_", " ") : undefined };
            }}
            onSelect={onEdit}
          />
          <ul aria-label="Task list" className="divide-y divide-border rounded-md border border-border">
            {tasks.map((task) => (
              <li key={task.key} className="flex flex-wrap items-center justify-between gap-2 px-3 py-2">
                <div className="flex min-w-0 flex-col gap-1">
                  <span className="flex flex-wrap items-center gap-1.5">
                    <span className="font-mono text-xs font-medium text-ink">{task.key}</span>
                    <Chip>{TASK_KIND_LABEL[task.kind]}</Chip>
                    {task.run_if && task.run_if !== "all_succeeded" ? <Chip tone="outline">{RUN_IF_LABEL[task.run_if]}</Chip> : null}
                  </span>
                  <span className="text-xs text-muted">
                    {(task.depends_on ?? []).length > 0 ? `After ${(task.depends_on ?? []).join(", ")}` : "Starts first"}
                  </span>
                </div>
                <div className="flex items-center gap-1">
                  <Button size="sm" variant="ghost" icon={Pencil} onClick={() => onEdit(task.key)} aria-label={`Edit task ${task.key}`}>
                    Edit
                  </Button>
                  <Button size="sm" variant="ghost" iconOnly icon={Trash2} onClick={() => onRemove(task.key)} aria-label={`Remove task ${task.key}`} />
                </div>
              </li>
            ))}
          </ul>
        </div>
      )}
      {errors && errors.length > 0 ? (
        <ul role="alert" className="mt-3 flex flex-col gap-0.5 text-xs text-destructive">
          {errors.map((e) => (
            <li key={e}>{e}</li>
          ))}
        </ul>
      ) : null}
    </Card>
  );
}
