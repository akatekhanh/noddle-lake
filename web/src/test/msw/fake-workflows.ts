// MSW handlers for the planned workflows API (openapi "Phase 7 - workflows")
// plus the workflow ACL, over an in-memory store. The store is tied to the
// fake db: resetFakeMetastore() replaces db.current after every test, which
// gives every test a fresh workflow store too. Responses carry caller_level
// (openapi Workflow / WorkflowSummary) so the UI can gate actions.
import { http, HttpResponse } from "msw";
import { dagIssues, defaultRepairSelection, repairPlan } from "@/features/workflows/dag";
import { DEFAULT_TASK } from "@/features/workflows/editor/draft";
import { MANUAL_TRIGGER } from "@/features/workflows/model";
import type { Compute, TaskRun, Workflow, WorkflowLevel, WorkflowRun, WorkflowSettings, WorkflowSummary } from "@/lib/api/endpoints/workflows";
import type { PermissionsChange, PrivilegeAssignment } from "@/lib/api/types";
import { db, type FakeDb } from "./fake-db";
import { caller } from "./fake-metastore";

const LAKE = "*/api/1.0/lake";
const LADDER: WorkflowLevel[] = ["CAN_VIEW", "CAN_MANAGE_RUN", "CAN_MANAGE", "IS_OWNER"];
const T0 = Date.UTC(2026, 11, 1, 6, 0, 0);

type Store = {
  workflows: Workflow[];
  runs: WorkflowRun[];
  acls: Record<string, PrivilegeAssignment[]>;
  computes: Compute[];
  /** Bodies of writes, newest last, for assertions. */
  writes: { op: string; id?: string; body: unknown }[];
};

const stores = new WeakMap<FakeDb, Store>();

/** The workflow store of the current test. */
export function workflowStore(): Store {
  let store = stores.get(db.current);
  if (!store) {
    store = { workflows: [], runs: [], acls: {}, computes: [], writes: [] };
    stores.set(db.current, store);
  }
  return store;
}

function error(status: number, code: string, message: string) {
  return HttpResponse.json({ error_code: code, message: `${code}: ${message}` }, { status });
}

function levelOf(id: string, principal = caller.principal): WorkflowLevel | null {
  const held = workflowStore().acls[id]?.find((a) => a.principal === principal)?.privileges ?? [];
  const best = Math.max(-1, ...held.map((p) => LADDER.indexOf(p as WorkflowLevel)));
  return best >= 0 ? LADDER[best]! : null;
}

function holds(id: string, wanted: WorkflowLevel): boolean {
  const level = levelOf(id);
  return level !== null && LADDER.indexOf(level) >= LADDER.indexOf(wanted);
}

function view(workflow: Workflow): Workflow {
  return { ...structuredClone(workflow), caller_level: levelOf(workflow.id) };
}

function runsOf(id: string): WorkflowRun[] {
  return workflowStore()
    .runs.filter((r) => r.workflow_id === id)
    .sort((a, b) => b.created_at - a.created_at);
}

function summary(workflow: Workflow): WorkflowSummary {
  return {
    id: workflow.id,
    name: workflow.name,
    owner: workflow.owner,
    run_as: workflow.run_as,
    trigger_kind: workflow.trigger?.kind ?? "manual",
    paused: workflow.paused,
    next_run_at: workflow.next_run_at ?? null,
    last_run: runsOf(workflow.id)[0] ?? null,
    caller_level: levelOf(workflow.id),
  };
}

/** The server-side checks of WorkflowSettings: a DAG of valid tasks naming known computes. */
function invalidSettings(body: WorkflowSettings): string | null {
  if (!body.name?.trim()) return "name is required";
  if (!body.tasks?.length) return "a workflow needs at least one task";
  const bad = body.tasks.find((t) => !/^[a-z0-9_-]+$/.test(t.key));
  if (bad) return `task key ${bad.key} is invalid`;
  const issue = dagIssues(body.tasks)[0];
  if (issue) return issue.kind === "cycle" ? `tasks form a cycle: ${issue.path.join(" -> ")}` : `${issue.kind} in ${issue.key}`;
  const computes = workflowStore().computes;
  const unknown = body.tasks.find((t) => t.compute_id && !computes.some((c) => c.id === t.compute_id));
  return unknown ? `task ${unknown.key} names an unknown compute` : null;
}

function nextRunAt(settings: WorkflowSettings): number | null {
  return settings.trigger?.kind === "cron" ? Date.now() + 3_600_000 : null;
}

/** Seeds a workflow owned by `owner` (default ann) with one task. */
export function seedWorkflow(extra: Partial<Workflow> = {}): Workflow {
  const owner = extra.owner ?? "ann";
  const workflow: Workflow = {
    id: crypto.randomUUID(),
    name: "nightly",
    description: null,
    run_as: owner,
    tasks: [{ ...DEFAULT_TASK, key: "load", sql: "SELECT 1" }],
    trigger: MANUAL_TRIGGER,
    parameters: [],
    max_concurrent_runs: 1,
    owner,
    paused: false,
    next_run_at: null,
    created_at: T0,
    created_by: owner,
    ...extra,
  };
  workflowStore().workflows.push(workflow);
  workflowStore().acls[workflow.id] = [{ principal: owner, privileges: ["IS_OWNER"] }];
  return workflow;
}

export function grantWorkflow(id: string, principal: string, level: WorkflowLevel) {
  const acl = (workflowStore().acls[id] ??= []);
  const entry = acl.find((a) => a.principal === principal);
  if (entry) entry.privileges = [...new Set([...entry.privileges, level])];
  else acl.push({ principal, privileges: [level] });
}

/** Seeds a run; every task of the workflow gets a task run in `taskStates` (default succeeded). */
export function seedWorkflowRun(
  workflow: Workflow,
  extra: Partial<WorkflowRun> = {},
  taskStates: Record<string, Partial<TaskRun>> = {},
): WorkflowRun {
  const created = extra.created_at ?? T0 + workflowStore().runs.length * 60_000;
  const run: WorkflowRun = {
    run_id: crypto.randomUUID(),
    workflow_id: workflow.id,
    state: "succeeded",
    trigger: "manual",
    attempt: 1,
    parameters: {},
    run_as: workflow.run_as,
    created_at: created,
    started_at: created,
    ended_at: created + 30_000,
    tasks: workflow.tasks.map((task) => ({
      task_key: task.key,
      state: "succeeded",
      attempt: 1,
      job_id: null,
      started_at: created,
      ended_at: created + 10_000,
      error: null,
      ...taskStates[task.key],
    })),
    ...extra,
  };
  workflowStore().runs.push(run);
  return run;
}

export function seedWorkflowCompute(name: string, extra: Partial<Compute> = {}): Compute {
  const compute: Compute = {
    id: crypto.randomUUID(),
    name,
    engine: "duckdb",
    kind: "job_pool",
    run_mode: "managed",
    placement: "classic",
    size: "Small",
    max_workers: 2,
    auto_stop_minutes: 30,
    state: "stopped",
    owner: "ann",
    created_at: T0,
    ...extra,
  };
  workflowStore().computes.push(compute);
  return compute;
}

function find(id: string): Workflow | undefined {
  return workflowStore().workflows.find((w) => w.id === id);
}

function findRun(id: string, runId: string): WorkflowRun | undefined {
  return workflowStore().runs.find((r) => r.workflow_id === id && r.run_id === runId);
}

/** 404 / 403 for a workflow the caller cannot reach at `level`; null when allowed. */
function refuse(id: string, level: WorkflowLevel) {
  if (!find(id)) return error(404, "NOT_FOUND", "no such workflow");
  if (!holds(id, level)) return error(403, "PERMISSION_DENIED", `you need ${level} on this workflow`);
  return null;
}

function startRun(workflow: Workflow, parameters: Record<string, string>): WorkflowRun {
  const active = runsOf(workflow.id).filter((r) => r.state === "queued" || r.state === "running").length;
  const skipped = active >= (workflow.max_concurrent_runs ?? 1);
  const defaults = Object.fromEntries((workflow.parameters ?? []).map((p) => [p.name, p.default ?? ""]));
  const now = Date.now();
  const run: WorkflowRun = {
    run_id: crypto.randomUUID(),
    workflow_id: workflow.id,
    state: skipped ? "skipped" : "queued",
    trigger: "manual",
    attempt: 1,
    parameters: { ...defaults, ...parameters },
    run_as: workflow.run_as,
    created_at: now,
    started_at: null,
    ended_at: skipped ? now : null,
    tasks: skipped ? [] : workflow.tasks.map((t) => ({ task_key: t.key, state: "queued", attempt: 1, job_id: null, started_at: null, ended_at: null, error: null })),
  };
  workflowStore().runs.push(run);
  return run;
}

function repair(workflow: Workflow, run: WorkflowRun, tasks: string[] | undefined) {
  if (run.state === "queued" || run.state === "running") return error(400, "INVALID_PARAMETER_VALUE", "the run is still active");
  const picked = tasks ?? defaultRepairSelection(run.tasks ?? []);
  if (picked.length === 0) return error(400, "INVALID_PARAMETER_VALUE", "nothing to repair");
  const unknown = picked.find((key) => !workflow.tasks.some((t) => t.key === key));
  if (unknown) return error(400, "INVALID_PARAMETER_VALUE", `unknown task ${unknown}`);
  const rerun = new Set(repairPlan(workflow.tasks, picked).rerun);
  run.attempt += 1;
  Object.assign(run, { state: "running", ended_at: null });
  run.tasks = (run.tasks ?? []).map((t) =>
    rerun.has(t.task_key) ? { ...t, state: "queued", attempt: t.attempt + 1, job_id: null, started_at: null, ended_at: null, error: null } : t,
  );
  return HttpResponse.json(run);
}

export const fakeWorkflowHandlers = [
  http.get(`${LAKE}/workflows`, () =>
    HttpResponse.json({
      workflows: workflowStore()
        .workflows.filter((w) => holds(w.id, "CAN_VIEW"))
        .sort((a, b) => a.name.localeCompare(b.name))
        .map(summary),
    }),
  ),
  http.post(`${LAKE}/workflows`, async ({ request }) => {
    const body = (await request.json()) as WorkflowSettings;
    workflowStore().writes.push({ op: "create", body });
    const invalid = invalidSettings(body);
    if (invalid) return error(400, "INVALID_PARAMETER_VALUE", invalid);
    const workflow = seedWorkflow({
      ...body,
      owner: caller.principal,
      created_by: caller.principal,
      run_as: body.run_as || caller.principal,
      next_run_at: nextRunAt(body),
      created_at: Date.now(),
    });
    return HttpResponse.json(view(workflow), { status: 201 });
  }),
  http.get(`${LAKE}/workflows/:id`, ({ params }) => {
    const id = String(params.id);
    return refuse(id, "CAN_VIEW") ?? HttpResponse.json(view(find(id)!));
  }),
  http.put(`${LAKE}/workflows/:id`, async ({ params, request }) => {
    const id = String(params.id);
    const body = (await request.json()) as WorkflowSettings;
    workflowStore().writes.push({ op: "update", id, body });
    const refusal = refuse(id, "CAN_MANAGE");
    if (refusal) return refusal;
    const workflow = find(id)!;
    if (body.run_as && body.run_as !== workflow.run_as && !holds(id, "IS_OWNER")) {
      return error(403, "PERMISSION_DENIED", "only the owner may change run_as");
    }
    const invalid = invalidSettings(body);
    if (invalid) return error(400, "INVALID_PARAMETER_VALUE", invalid);
    Object.assign(workflow, { ...body, run_as: body.run_as || workflow.run_as, next_run_at: nextRunAt(body) });
    return HttpResponse.json(view(workflow));
  }),
  http.delete(`${LAKE}/workflows/:id`, ({ params }) => {
    const id = String(params.id);
    const refusal = refuse(id, "IS_OWNER");
    if (refusal) return refusal;
    const store = workflowStore();
    store.workflows = store.workflows.filter((w) => w.id !== id);
    return new HttpResponse(null, { status: 204 });
  }),
  http.post(`${LAKE}/workflows/:id/pause`, async ({ params, request }) => {
    const id = String(params.id);
    const { paused } = (await request.json()) as { paused: boolean };
    const refusal = refuse(id, "CAN_MANAGE");
    if (refusal) return refusal;
    const workflow = find(id)!;
    workflow.paused = paused;
    return HttpResponse.json(view(workflow));
  }),
  http.get(`${LAKE}/workflows/:id/runs`, ({ params }) => {
    const id = String(params.id);
    return refuse(id, "CAN_VIEW") ?? HttpResponse.json({ runs: runsOf(id) });
  }),
  http.post(`${LAKE}/workflows/:id/runs`, async ({ params, request }) => {
    const id = String(params.id);
    const body = ((await request.json().catch(() => ({}))) ?? {}) as { parameters?: Record<string, string> };
    workflowStore().writes.push({ op: "run", id, body });
    const refusal = refuse(id, "CAN_MANAGE_RUN");
    if (refusal) return refusal;
    return HttpResponse.json(startRun(find(id)!, body.parameters ?? {}), { status: 201 });
  }),
  http.get(`${LAKE}/workflows/:id/runs/:runId`, ({ params }) => {
    const id = String(params.id);
    const refusal = refuse(id, "CAN_VIEW");
    if (refusal) return refusal;
    const run = findRun(id, String(params.runId));
    return run ? HttpResponse.json(run) : error(404, "NOT_FOUND", "no such run");
  }),
  http.post(`${LAKE}/workflows/:id/runs/:runId/cancel`, ({ params }) => {
    const id = String(params.id);
    const refusal = refuse(id, "CAN_MANAGE_RUN");
    if (refusal) return refusal;
    const run = findRun(id, String(params.runId));
    if (!run) return error(404, "NOT_FOUND", "no such run");
    if (run.state !== "queued" && run.state !== "running") return error(400, "INVALID_PARAMETER_VALUE", `the run is ${run.state}`);
    const now = Date.now();
    run.tasks = (run.tasks ?? []).map((t) => (t.state === "queued" || t.state === "running" ? { ...t, state: "cancelled", ended_at: now } : t));
    Object.assign(run, { state: "cancelled", ended_at: now });
    return HttpResponse.json(run);
  }),
  http.post(`${LAKE}/workflows/:id/runs/:runId/repair`, async ({ params, request }) => {
    const id = String(params.id);
    const body = ((await request.json().catch(() => ({}))) ?? {}) as { tasks?: string[] };
    workflowStore().writes.push({ op: "repair", id, body });
    const refusal = refuse(id, "CAN_MANAGE_RUN");
    if (refusal) return refusal;
    const run = findRun(id, String(params.runId));
    return run ? repair(find(id)!, run, body.tasks) : error(404, "NOT_FOUND", "no such run");
  }),
  http.get(`${LAKE}/workflows/:id/permissions`, ({ params }) => {
    const id = String(params.id);
    return refuse(id, "CAN_MANAGE") ?? HttpResponse.json({ privilege_assignments: workflowStore().acls[id] ?? [] });
  }),
  http.patch(`${LAKE}/workflows/:id/permissions`, async ({ params, request }) => {
    const id = String(params.id);
    const refusal = refuse(id, "CAN_MANAGE");
    if (refusal) return refusal;
    const { changes } = (await request.json()) as { changes: PermissionsChange[] };
    if (changes.some((c) => c.add?.includes("IS_OWNER"))) return error(400, "INVALID_PARAMETER_VALUE", "IS_OWNER cannot be granted");
    const list = workflowStore().acls[id] ?? [];
    for (const change of changes) {
      const entry = list.find((g) => g.principal === change.principal) ?? { principal: change.principal, privileges: [] };
      if (!list.includes(entry)) list.push(entry);
      entry.privileges = [...new Set([...entry.privileges, ...(change.add ?? [])])].filter((p) => !change.remove?.includes(p));
    }
    workflowStore().acls[id] = list.filter((g) => g.privileges.length > 0);
    return HttpResponse.json({ privilege_assignments: workflowStore().acls[id] });
  }),
];

/**
 * listComputes for the workflow editor's compute picker. Not registered
 * globally (the compute area owns that fake); workflow tests add it with
 * server.use(...fakeWorkflowComputeHandlers).
 */
export const fakeWorkflowComputeHandlers = [
  http.get(`${LAKE}/computes`, ({ request }) => {
    const kind = new URL(request.url).searchParams.get("kind");
    return HttpResponse.json({ computes: workflowStore().computes.filter((c) => !kind || c.kind === kind) });
  }),
];
