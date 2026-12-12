"use client";

import type { ReactNode } from "react";
import { Card, SlideOver } from "@/components/kit";
import type { Workflow, WorkflowTask } from "@/lib/api/endpoints/workflows";
import { formatDuration } from "@/lib/format";
import { useUrlState } from "@/lib/url-state";
import { taskSubtitle } from "../editor/tasks-card";
import { DagGraph } from "../graph/dag-graph";
import { RUN_IF_LABEL, TASK_KIND_LABEL } from "../model";

export type Fact = { label: string; value: ReactNode; mono?: boolean };

/** Key-value facts in two columns (one on phones). */
export function Facts({ items }: { items: Fact[] }) {
  return (
    <dl className="grid grid-cols-1 gap-x-6 gap-y-2.5 sm:grid-cols-[max-content_1fr]">
      {items.map((item) => (
        <div key={item.label} className="contents">
          <dt className="text-xs text-muted">{item.label}</dt>
          <dd className={item.mono ? "font-mono text-xs break-all text-foreground" : "text-[13px] break-words text-foreground"}>{item.value ?? "-"}</dd>
        </div>
      ))}
    </dl>
  );
}

function seconds(value: number | undefined, zero: string): string {
  return value ? formatDuration(value * 1000) : zero;
}

export function taskFacts(task: WorkflowTask): Fact[] {
  const facts: Fact[] = [
    { label: "Kind", value: TASK_KIND_LABEL[task.kind] },
    { label: "Depends on", value: (task.depends_on ?? []).join(", ") || "Nothing; starts first", mono: (task.depends_on ?? []).length > 0 },
    { label: "Runs when", value: RUN_IF_LABEL[task.run_if ?? "all_succeeded"] },
    { label: "Compute", value: task.compute_id ?? "Workspace default", mono: Boolean(task.compute_id) },
    { label: "Retries", value: `${task.max_retries ?? 0}, ${seconds(task.retry_delay_seconds ?? 60, "no")} apart` },
    { label: "Timeout", value: seconds(task.timeout_seconds, "None") },
  ];
  if (task.kind === "sql") facts.push({ label: "Default catalog", value: task.catalog ?? "None" });
  else facts.push({ label: "Target", value: task.target_id ?? "-", mono: true });
  return facts;
}

/** Tasks tab: the DAG; a task's configuration opens in a slide-over (?task=). */
export function TasksTab({ workflow }: { workflow: Workflow }) {
  const { get, patch } = useUrlState();
  const byKey = new Map(workflow.tasks.map((t) => [t.key, t]));
  const open = byKey.get(get("task") ?? "") ?? null;
  return (
    <>
      <Card title="Task graph" description="Arrows point from a task to the tasks that wait for it; dashed arrows lead to a task with its own run condition.">
        <DagGraph
          aria-label="Task graph"
          tasks={workflow.tasks}
          describe={(key) => ({ subtitle: taskSubtitle(byKey.get(key)!) })}
          selected={open?.key}
          onSelect={(key) => patch({ task: key }, "push")}
        />
      </Card>
      <SlideOver open={open !== null} onOpenChange={(next) => !next && patch({ task: null })} title={open ? `Task ${open.key}` : "Task"} subtitle={open ? TASK_KIND_LABEL[open.kind] : undefined}>
        {open ? (
          <div className="flex flex-col gap-4">
            <Facts items={taskFacts(open)} />
            {open.kind === "sql" ? (
              <div className="flex flex-col gap-1">
                <span className="text-xs font-medium text-foreground">SQL</span>
                <pre className="overflow-x-auto rounded-md border border-border bg-subtle p-3 font-mono text-xs leading-5 whitespace-pre-wrap text-foreground">{open.sql}</pre>
              </div>
            ) : null}
          </div>
        ) : null}
      </SlideOver>
    </>
  );
}
