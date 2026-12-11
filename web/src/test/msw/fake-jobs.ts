// MSW handlers for the jobs API over the fake db: list, submit, get, cancel
// and the job ACL, with the real error shape. Levels follow the model: the
// job ACL (IS_OWNER included), and a WORKSPACE_ADMIN of the job's workspace
// holds CAN_MANAGE (members absent = the caller is that admin, as in
// fake-metastore). Every response carries the caller's caller_level.
import { http, HttpResponse } from "msw";
import type { Job, PermissionsChange } from "@/lib/api/types";
import { db, TEST_WORKSPACE } from "./fake-db";
import { caller } from "./fake-metastore";

const LAKE = "*/api/1.0/lake";
type Level = NonNullable<Job["caller_level"]>;
const LADDER: Level[] = ["CAN_VIEW", "CAN_MANAGE_RUN", "CAN_MANAGE", "IS_OWNER"];

function error(status: number, code: string, message: string) {
  return HttpResponse.json({ error_code: code, message: `${code}: ${message}` }, { status });
}

function isWorkspaceAdmin(workspaceId: string, principal: string): boolean {
  const members = db.current.members[workspaceId];
  if (!members) return principal === caller.principal;
  return members.some((m) => m.principal === principal && m.roles.includes("WORKSPACE_ADMIN"));
}

/** The principal's highest level on the job, or null. */
function levelOf(job: Job, principal: string): Level | null {
  const granted = db.current.jobAcls[job.id]?.find((entry) => entry.principal === principal)?.privileges ?? [];
  const levels = granted.filter((p): p is Level => LADDER.includes(p as Level));
  if (isWorkspaceAdmin(job.workspace_id, principal)) levels.push("CAN_MANAGE");
  return levels.reduce<Level | null>((best, l) => (best === null || LADDER.indexOf(l) > LADDER.indexOf(best) ? l : best), null);
}

function holds(job: Job, principal: string, wanted: Exclude<Level, "IS_OWNER">): boolean {
  const level = levelOf(job, principal);
  return level !== null && LADDER.indexOf(level) >= LADDER.indexOf(wanted);
}

function view(job: Job): Job {
  return { ...job, caller_level: levelOf(job, caller.principal) };
}

function find(id: string): Job | undefined {
  return db.current.jobs.find((job) => job.id === id);
}

export const fakeJobHandlers = [
  http.get(`${LAKE}/jobs`, ({ request }) => {
    const url = new URL(request.url);
    const state = url.searchParams.get("state");
    const max = Number(url.searchParams.get("max_results") ?? "") || 100;
    const offset = Number(url.searchParams.get("page_token") ?? "0");
    if (!Number.isInteger(offset) || offset < 0) return error(400, "INVALID_PARAMETER_VALUE", "bad page_token");
    const header = request.headers.get("x-lake-workspace");
    const workspace = db.current.workspaces.find((w) => w.id === header || w.name === header) ?? TEST_WORKSPACE;
    const candidates = db.current.jobs
      .filter((job) => job.workspace_id === workspace.id && (!state || job.status === state))
      .sort((a, b) => b.created_at - a.created_at || (a.id < b.id ? 1 : -1));
    const slice = candidates.slice(offset, offset + max);
    const jobs = slice.filter((job) => holds(job, caller.principal, "CAN_VIEW")).map(view);
    const next = offset + max < candidates.length ? String(offset + max) : undefined;
    return HttpResponse.json({ jobs, next_page_token: next });
  }),
  http.post(`${LAKE}/jobs`, async ({ request }) => {
    const body = (await request.json()) as { kind: Job["kind"]; max_attempts?: number; payload?: Job["payload"] };
    const job: Job = {
      id: crypto.randomUUID(),
      workspace_id: TEST_WORKSPACE.id,
      kind: body.kind,
      status: "pending",
      owner: caller.principal,
      run_as: caller.principal,
      attempt: 0,
      max_attempts: body.max_attempts ?? 3,
      claimed_by: null,
      lease_expires_at: null,
      error: null,
      result: null,
      created_at: Date.now(),
      finished_at: null,
      payload: body.payload ?? {},
      caller_level: null,
    };
    db.current.jobs.push(job);
    db.current.jobAcls[job.id] = [{ principal: caller.principal, privileges: ["IS_OWNER"] }];
    return HttpResponse.json(view(job), { status: 202 });
  }),
  http.get(`${LAKE}/jobs/:id`, ({ params }) => {
    const job = find(String(params.id));
    if (!job) return error(404, "NOT_FOUND", "no such job");
    if (!holds(job, caller.principal, "CAN_VIEW")) return error(403, "PERMISSION_DENIED", "you may not view this job");
    return HttpResponse.json(view(job));
  }),
  http.post(`${LAKE}/jobs/:id/cancel`, ({ params }) => {
    const job = find(String(params.id));
    if (!job) return error(404, "NOT_FOUND", "no such job");
    if (!holds(job, caller.principal, "CAN_MANAGE_RUN")) return error(403, "PERMISSION_DENIED", "you need CAN_MANAGE_RUN");
    if (job.status !== "pending" && job.status !== "running") return error(400, "INVALID_PARAMETER_VALUE", `the job is ${job.status}`);
    Object.assign(job, { status: "cancelled", finished_at: Date.now() });
    return HttpResponse.json(view(job));
  }),
  http.get(`${LAKE}/jobs/:id/permissions`, ({ params }) => {
    const job = find(String(params.id));
    if (!job) return error(404, "NOT_FOUND", "no such job");
    if (!holds(job, caller.principal, "CAN_MANAGE")) return error(403, "PERMISSION_DENIED", "you need CAN_MANAGE");
    return HttpResponse.json({ privilege_assignments: db.current.jobAcls[job.id] ?? [] });
  }),
  http.patch(`${LAKE}/jobs/:id/permissions`, async ({ params, request }) => {
    const job = find(String(params.id));
    if (!job) return error(404, "NOT_FOUND", "no such job");
    if (!holds(job, caller.principal, "CAN_MANAGE")) return error(403, "PERMISSION_DENIED", "you need CAN_MANAGE");
    const { changes } = (await request.json()) as { changes: PermissionsChange[] };
    if (changes.some((c) => c.add?.includes("IS_OWNER"))) return error(400, "INVALID_PARAMETER_VALUE", "IS_OWNER cannot be granted");
    const list = db.current.jobAcls[job.id] ?? [];
    for (const change of changes) {
      const entry = list.find((g) => g.principal === change.principal) ?? { principal: change.principal, privileges: [] };
      if (!list.includes(entry)) list.push(entry);
      entry.privileges = [...new Set([...entry.privileges, ...(change.add ?? [])])].filter((p) => !change.remove?.includes(p));
    }
    db.current.jobAcls[job.id] = list.filter((g) => g.privileges.length > 0);
    return HttpResponse.json({ privilege_assignments: db.current.jobAcls[job.id] });
  }),
];
