"use client";

import Link from "next/link";
import { cn, normalizeStatus, STATUS } from "@/components/kit";
import type { TaskRun, WorkflowRun, WorkflowRunState, WorkflowTask } from "@/lib/api/endpoints/workflows";
import { formatDuration, formatTimestamp } from "@/lib/format";
import { topologicalOrder } from "../dag";
import { runDuration, shortRunId, stateLabel as label, statusProps } from "../model";

type Props = { tasks: readonly WorkflowTask[]; runs: readonly WorkflowRun[]; runHref: (run: WorkflowRun, task?: string) => string; now: number };

/** Columns the matrix shows: the newest runs, oldest on the left. */
export const MATRIX_RUNS = 20;

function StateGlyph({ state }: { state: WorkflowRunState }) {
  const style = STATUS[normalizeStatus(statusProps(state).status)];
  const Icon = style.icon;
  return <Icon aria-hidden className={cn("size-3.5", style.iconClass)} />;
}

function barClass(state: WorkflowRunState): string {
  if (state === "failed") return "bg-destructive";
  if (state === "succeeded" || state === "running") return "bg-ink";
  return "bg-muted/50";
}


/**
 * Run matrix: runs as columns (a bar scaled to the run's duration over a
 * state icon), tasks as rows, one state cell per task run. Every cell links
 * to the run.
 */
export function RunsMatrix({ tasks, runs, runHref, now }: Props) {
  const columns = runs.slice(0, MATRIX_RUNS).reverse();
  const order = topologicalOrder(tasks);
  const durations = columns.map((run) => runDuration(run, now) ?? 0);
  const longest = Math.max(1, ...durations);
  const taskRun = (run: WorkflowRun, key: string): TaskRun | undefined => run.tasks?.find((t) => t.task_key === key);

  return (
    <div className="overflow-x-auto">
      <table aria-label="Run matrix" className="border-separate border-spacing-0 text-xs">
        <thead>
          <tr>
            <th scope="col" className="sticky left-0 bg-surface pr-3 text-left align-bottom text-[11px] font-medium text-muted">
              Task
            </th>
            {columns.map((run, i) => (
              <th key={run.run_id} scope="col" className="px-0.5 align-bottom">
                <Link
                  href={runHref(run)}
                  aria-label={`Run ${shortRunId(run.run_id)}, ${label(run.state)}, ${formatTimestamp(run.created_at)}, ${formatDuration(durations[i])}`}
                  title={`${formatTimestamp(run.created_at)} - ${label(run.state)} - ${formatDuration(durations[i])}`}
                  className="flex w-6 flex-col items-center gap-1 rounded py-0.5 hover:bg-subtle"
                >
                  <span className="flex h-10 w-2.5 items-end overflow-hidden rounded-sm bg-subtle">
                    <span className={cn("w-full rounded-sm", barClass(run.state))} style={{ height: `${Math.max(8, (durations[i]! / longest) * 100)}%` }} />
                  </span>
                  <StateGlyph state={run.state} />
                </Link>
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {order.map((key) => (
            <tr key={key}>
              <th scope="row" className="sticky left-0 max-w-48 truncate bg-surface py-0.5 pr-3 text-left font-mono font-medium text-ink">
                {key}
              </th>
              {columns.map((run) => {
                const task = taskRun(run, key);
                return (
                  <td key={run.run_id} className="px-0.5 py-0.5 text-center">
                    {task ? (
                      <Link
                        href={runHref(run, key)}
                        aria-label={`${key} in run ${shortRunId(run.run_id)}: ${label(task.state)}${task.attempt > 1 ? `, attempt ${task.attempt}` : ""}`}
                        className={cn(
                          "inline-flex size-6 items-center justify-center rounded border hover:bg-subtle",
                          task.state === "failed" ? "border-destructive/60" : "border-border",
                        )}
                      >
                        <StateGlyph state={task.state} />
                      </Link>
                    ) : (
                      <span title={`${key} did not run in this run`} className="inline-flex size-6 items-center justify-center text-muted">
                        -<span className="sr-only">{`${key} did not run in ${shortRunId(run.run_id)}`}</span>
                      </span>
                    )}
                  </td>
                );
              })}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
