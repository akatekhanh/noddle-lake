import type {
  TaskRun,
  Workflow,
  WorkflowLevel,
  WorkflowParameterType,
  WorkflowRun,
  WorkflowRunIf,
  WorkflowRunState,
  WorkflowSummary,
  WorkflowTaskKind,
  WorkflowTrigger,
} from "@/lib/api/endpoints/workflows";
import { normalizeStatus, STATUS } from "@/components/kit";
import type { WorkspaceLevel } from "@/lib/api/types";
import { formatTimestamp } from "@/lib/format";
import { describeCron, parseCron } from "./cron";

// Vocabulary and access rules of the workflows area, from business-spec
// workflows and workspace_objects (workflow).

export const TASK_KINDS: WorkflowTaskKind[] = ["sql", "mart_refresh", "synced_table_refresh", "change_feed_refresh", "run_workflow"];

export const TASK_KIND_LABEL: Record<WorkflowTaskKind, string> = {
  sql: "SQL",
  mart_refresh: "Mart refresh",
  synced_table_refresh: "Synced table refresh",
  change_feed_refresh: "Change feed refresh",
  run_workflow: "Run workflow",
};

export const RUN_IF: WorkflowRunIf[] = ["all_succeeded", "all_done", "at_least_one_failed"];

export const RUN_IF_LABEL: Record<WorkflowRunIf, string> = {
  all_succeeded: "All dependencies succeeded",
  all_done: "All dependencies are done",
  at_least_one_failed: "At least one dependency failed",
};

export const PARAMETER_TYPES: WorkflowParameterType[] = ["string", "long", "double", "boolean", "date", "timestamp"];

export const RUN_STATES: WorkflowRunState[] = ["queued", "running", "succeeded", "failed", "cancelled", "skipped"];

/** Task keys: lowercase letters, digits, underscores and hyphens (openapi WorkflowTask.key). */
export const TASK_KEY = /^[a-z0-9_-]+$/;

/** Parameter names bind in SQL as :name. */
export const PARAMETER_NAME = /^[A-Za-z_][A-Za-z0-9_]*$/;

const LADDER: WorkflowLevel[] = ["CAN_VIEW", "CAN_MANAGE_RUN", "CAN_MANAGE", "IS_OWNER"];

/**
 * The caller's level on a workflow: the server's caller_level when it sends
 * one; otherwise IS_OWNER for the owner, CAN_MANAGE for a workspace admin
 * (like jobs), and null (view only) for anyone else. It decides which
 * actions show; the server checks every call.
 */
export function callerLevel(
  workflow: Pick<Workflow | WorkflowSummary, "owner" | "caller_level">,
  me: string,
  workspaceLevel?: WorkspaceLevel,
): WorkflowLevel | null {
  if (workflow.caller_level) return workflow.caller_level;
  if (workflow.owner === me) return "IS_OWNER";
  return workspaceLevel === "WORKSPACE_ADMIN" ? "CAN_MANAGE" : null;
}

export function atLeast(level: WorkflowLevel | null, wanted: WorkflowLevel): boolean {
  return level !== null && LADDER.indexOf(level) >= LADDER.indexOf(wanted);
}

/** What a level lets the caller do in the UI (AC-WF-03). */
export function abilities(level: WorkflowLevel | null) {
  return {
    run: atLeast(level, "CAN_MANAGE_RUN"),
    edit: atLeast(level, "CAN_MANAGE"),
    managePermissions: atLeast(level, "CAN_MANAGE"),
    changeRunAs: atLeast(level, "IS_OWNER"),
    remove: atLeast(level, "IS_OWNER"),
  };
}

export type Abilities = ReturnType<typeof abilities>;

export function isRunActive(run: Pick<WorkflowRun, "state"> | null | undefined): boolean {
  return run?.state === "queued" || run?.state === "running";
}

export function isTaskActive(task: Pick<TaskRun, "state">): boolean {
  return task.state === "queued" || task.state === "running";
}

/** A finished run with a failed or cancelled task can be repaired. */
export function canRepair(run: WorkflowRun): boolean {
  return !isRunActive(run) && (run.tasks ?? []).some((t) => t.state === "failed" || t.state === "cancelled");
}

/** Run duration: start to end, or to `now` while active. */
export function runDuration(item: { started_at?: number | null; ended_at?: number | null; state: string }, now: number): number | null {
  if (!item.started_at) return null;
  if (item.ended_at) return item.ended_at - item.started_at;
  return item.state === "running" ? now - item.started_at : null;
}

/**
 * A trigger with the contract's defaults filled in (the generated type makes
 * every field with a default required): UTC, no minimum interval.
 */
export function makeTrigger(kind: WorkflowTrigger["kind"], extra: Partial<WorkflowTrigger> = {}): WorkflowTrigger {
  return { kind, timezone: "UTC", min_interval_seconds: 0, ...extra };
}

export const MANUAL_TRIGGER: WorkflowTrigger = makeTrigger("manual");

export const TRIGGER_LABEL: Record<WorkflowTrigger["kind"] | "repair", string> = {
  manual: "Manual",
  cron: "Schedule",
  table_update: "Table update",
  repair: "Repair",
};

/** One line about a trigger: "Manual", "At 06:00, every day (UTC)", "Table update: 2 tables". */
export function triggerSummary(trigger: WorkflowTrigger | undefined): string {
  if (!trigger || trigger.kind === "manual") return "Manual";
  if (trigger.kind === "cron") {
    const parsed = parseCron(trigger.cron ?? "");
    return parsed.ok ? describeCron(parsed.spec, trigger.timezone ?? "UTC") : `Cron ${trigger.cron ?? ""}`;
  }
  const tables = trigger.tables ?? [];
  return tables.length === 1 ? `When ${tables[0]} changes` : `When any of ${tables.length} tables changes`;
}

/** The next-run line under a scheduled workflow's trigger. */
export function nextRunLine(nextRunAt: number | null | undefined, paused: boolean): string | null {
  if (paused) return "Paused";
  return nextRunAt ? `Next run ${formatTimestamp(nextRunAt)}` : null;
}

export function shortRunId(id: string): string {
  return id.slice(0, 8);
}

/** StatusPill input for a run or task state; queued and skipped keep their own words. */
export function statusProps(state: WorkflowRunState): { status: string; label?: string } {
  if (state === "skipped") return { status: "unknown", label: "Skipped" };
  if (state === "queued") return { status: "pending", label: "Queued" };
  return { status: state };
}

/** The word a run or task state reads as (the StatusPill label). */
export function stateLabel(state: WorkflowRunState): string {
  const props = statusProps(state);
  return props.label ?? STATUS[normalizeStatus(props.status)].label;
}
