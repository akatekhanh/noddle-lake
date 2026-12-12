import type {
  Workflow,
  WorkflowParameter,
  WorkflowParameterType,
  WorkflowSettings,
  WorkflowTask,
  WorkflowTrigger,
} from "@/lib/api/endpoints/workflows";
import { isValidTimezone, parseCron } from "../cron";
import { dagIssues, describeIssue, findCycle } from "../dag";
import { MANUAL_TRIGGER, makeTrigger, PARAMETER_NAME, TASK_KEY } from "../model";

// The editor's working copy of a workflow and its client-side checks. The
// server repeats every check (createWorkflow / updateWorkflow).

export type Draft = {
  name: string;
  description: string;
  run_as: string;
  tasks: WorkflowTask[];
  trigger: WorkflowTrigger;
  parameters: WorkflowParameter[];
  max_concurrent_runs: number;
};

export const DEFAULT_TASK: WorkflowTask = {
  key: "",
  kind: "sql",
  depends_on: [],
  run_if: "all_succeeded",
  compute_id: null,
  sql: "",
  max_retries: 0,
  retry_delay_seconds: 60,
  timeout_seconds: 0,
};

export function emptyDraft(): Draft {
  return { name: "", description: "", run_as: "", tasks: [], trigger: MANUAL_TRIGGER, parameters: [], max_concurrent_runs: 1 };
}

export function draftFrom(workflow: Workflow): Draft {
  return {
    name: workflow.name,
    description: workflow.description ?? "",
    run_as: workflow.run_as ?? "",
    tasks: structuredClone(workflow.tasks),
    trigger: structuredClone(workflow.trigger ?? MANUAL_TRIGGER),
    parameters: structuredClone(workflow.parameters ?? []),
    max_concurrent_runs: workflow.max_concurrent_runs ?? 1,
  };
}

/** A key not used by any task yet: task_1, task_2, ... */
export function freshKey(tasks: readonly WorkflowTask[]): string {
  for (let n = tasks.length + 1; ; n += 1) {
    const key = `task_${n}`;
    if (!tasks.some((t) => t.key === key)) return key;
  }
}

/** Replaces the task `oldKey` with `task`, renaming it in every depends_on. */
export function upsertTask(tasks: readonly WorkflowTask[], oldKey: string | null, task: WorkflowTask): WorkflowTask[] {
  if (oldKey === null) return [...tasks, task];
  return tasks.map((t) => {
    if (t.key === oldKey) return task;
    if (oldKey === task.key || !t.depends_on?.includes(oldKey)) return t;
    return { ...t, depends_on: t.depends_on.map((d) => (d === oldKey ? task.key : d)) };
  });
}

/** Removes a task and drops it from every depends_on. */
export function removeTask(tasks: readonly WorkflowTask[], key: string): WorkflowTask[] {
  return tasks.filter((t) => t.key !== key).map((t) => (t.depends_on?.includes(key) ? { ...t, depends_on: t.depends_on.filter((d) => d !== key) } : t));
}

export type TaskErrors = Partial<Record<"key" | "depends_on" | "target" | "sql" | "numbers", string>>;

/**
 * Field errors of one task inside the draft: `others` are the draft's other
 * tasks; the cycle check runs as if this task were already saved.
 */
export function validateTask(task: WorkflowTask, others: readonly WorkflowTask[]): TaskErrors {
  const errors: TaskErrors = {};
  if (!TASK_KEY.test(task.key)) errors.key = "Use lowercase letters, digits, underscores and hyphens.";
  else if (others.some((t) => t.key === task.key)) errors.key = `Another task is already called ${task.key}.`;
  const cycle = findCycle([task, ...others]);
  if (cycle?.includes(task.key)) errors.depends_on = `This creates a cycle: ${cycle.join(" -> ")}.`;
  if (task.kind === "sql" && !task.sql?.trim()) errors.sql = "Enter the SQL this task runs.";
  if (task.kind !== "sql" && !task.target_id) errors.target = "Pick what this task refreshes or runs.";
  const numbers = [task.max_retries, task.retry_delay_seconds, task.timeout_seconds];
  if (numbers.some((n) => n !== undefined && (!Number.isInteger(n) || n < 0))) errors.numbers = "Retries, delay and timeout are whole numbers, 0 or more.";
  return errors;
}

/** Why `value` is not a valid `type` literal, or null. Empty means no value. */
export function parameterValueError(type: WorkflowParameterType, value: string): string | null {
  if (value === "") return null;
  switch (type) {
    case "long":
      return /^-?\d+$/.test(value) ? null : "A whole number.";
    case "double":
      return /^-?(\d+\.?\d*|\.\d+)([eE][-+]?\d+)?$/.test(value) ? null : "A number.";
    case "boolean":
      return value === "true" || value === "false" ? null : "true or false.";
    case "date":
      return /^\d{4}-\d{2}-\d{2}$/.test(value) && !Number.isNaN(Date.parse(value)) ? null : "A date, YYYY-MM-DD.";
    case "timestamp":
      return /^\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}/.test(value) && !Number.isNaN(Date.parse(value)) ? null : "A timestamp, YYYY-MM-DDTHH:MM[:SS][Z].";
    default:
      return null;
  }
}

export type DraftErrors = {
  name?: string;
  tasks?: string[];
  trigger?: string;
  parameters?: Record<number, string>;
  max_concurrent_runs?: string;
};

function triggerError(trigger: WorkflowTrigger): string | undefined {
  if (trigger.kind === "cron") {
    const parsed = parseCron(trigger.cron ?? "");
    if (!parsed.ok) return parsed.error;
    if (!isValidTimezone(trigger.timezone ?? "UTC")) return `Unknown timezone ${trigger.timezone}.`;
  }
  if (trigger.kind === "table_update") {
    if (!trigger.tables?.length) return "Watch at least one table.";
    if ((trigger.min_interval_seconds ?? 0) < 0) return "The minimum interval is 0 or more seconds.";
  }
  return undefined;
}

function parameterErrors(parameters: readonly WorkflowParameter[]): Record<number, string> | undefined {
  const errors: Record<number, string> = {};
  parameters.forEach((p, i) => {
    if (!PARAMETER_NAME.test(p.name)) errors[i] = "Name: a letter or underscore, then letters, digits or underscores.";
    else if (parameters.findIndex((q) => q.name === p.name) !== i) errors[i] = `Another parameter is called ${p.name}.`;
    else {
      const bad = parameterValueError(p.type, p.default ?? "");
      if (bad) errors[i] = `Default: ${bad}`;
    }
  });
  return Object.keys(errors).length > 0 ? errors : undefined;
}

/** Every problem that blocks saving; empty object when the draft can be saved. */
export function validateDraft(draft: Draft): DraftErrors {
  const errors: DraftErrors = {};
  if (!draft.name.trim()) errors.name = "Name the workflow.";
  const taskErrors = dagIssues(draft.tasks).map(describeIssue);
  if (draft.tasks.length === 0) taskErrors.unshift("Add at least one task.");
  draft.tasks.forEach((task) => {
    const problems = validateTask(task, draft.tasks.filter((t) => t !== task));
    const first = problems.key ?? problems.sql ?? problems.target ?? problems.numbers;
    if (first) taskErrors.push(`Task ${task.key || "(no key)"}: ${first}`);
  });
  if (taskErrors.length > 0) errors.tasks = [...new Set(taskErrors)];
  const trigger = triggerError(draft.trigger);
  if (trigger) errors.trigger = trigger;
  const parameters = parameterErrors(draft.parameters);
  if (parameters) errors.parameters = parameters;
  if (!Number.isInteger(draft.max_concurrent_runs) || draft.max_concurrent_runs < 1) errors.max_concurrent_runs = "At least 1.";
  return errors;
}

export function hasErrors(errors: DraftErrors): boolean {
  return Object.keys(errors).length > 0;
}

function cleanTask(task: WorkflowTask): WorkflowTask {
  const base: WorkflowTask = {
    key: task.key,
    kind: task.kind,
    depends_on: task.depends_on ?? [],
    run_if: task.run_if ?? "all_succeeded",
    compute_id: task.compute_id ?? null,
    max_retries: task.max_retries ?? 0,
    retry_delay_seconds: task.retry_delay_seconds ?? 60,
    timeout_seconds: task.timeout_seconds ?? 0,
  };
  if (task.kind === "sql") return { ...base, sql: task.sql ?? "", ...(task.catalog ? { catalog: task.catalog } : {}) };
  return { ...base, target_id: task.target_id };
}

function cleanTrigger(trigger: WorkflowTrigger): WorkflowTrigger {
  if (trigger.kind === "cron") return makeTrigger("cron", { cron: trigger.cron?.trim(), timezone: trigger.timezone || "UTC" });
  if (trigger.kind === "table_update") {
    return makeTrigger("table_update", { tables: trigger.tables ?? [], min_interval_seconds: trigger.min_interval_seconds || 0 });
  }
  return MANUAL_TRIGGER;
}

/** The request body; run_as is sent only when the caller may change it and set one. */
export function toSettings(draft: Draft, sendRunAs: boolean): WorkflowSettings {
  return {
    name: draft.name.trim(),
    description: draft.description.trim() || null,
    ...(sendRunAs && draft.run_as.trim() ? { run_as: draft.run_as.trim() } : {}),
    tasks: draft.tasks.map(cleanTask),
    trigger: cleanTrigger(draft.trigger),
    parameters: draft.parameters.map((p) => ({ name: p.name, type: p.type, default: p.default === "" ? null : (p.default ?? null) })),
    max_concurrent_runs: draft.max_concurrent_runs,
  };
}
