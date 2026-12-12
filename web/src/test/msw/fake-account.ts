// MSW handlers for the console-support and identity APIs over the fake db:
// getCurrentPrincipal, account workspaces and their members, data planes,
// workspace members and SCIM groups, with the real error shapes.
import { http, HttpResponse } from "msw";
import type { PermissionsChange, ScimGroup, ScimPatchOp, WorkspaceMember } from "@/lib/api/types";
import { db } from "./fake-db";
import { accountAdminFrom, checkScimPatch, identity } from "./fake-identity";
import { caller } from "./fake-metastore";

const LAKE = "*/api/1.0/lake";
const GROUPS = "*/api/2.0/preview/scim/v2/Groups";

function error(status: number, code: string, message: string) {
  return HttpResponse.json({ error_code: code, message: `${code}: ${message}` }, { status });
}

function scimError(status: number, detail: string) {
  return HttpResponse.json({ schemas: ["urn:ietf:params:scim:api:messages:2.0:Error"], status: String(status), detail }, { status });
}

const isAdmin = () => db.current.accountAdmins.includes(caller.principal);

/** Member rows of a workspace; a workspace nobody set up lists the caller as its admin. */
export function membersOf(id: string): WorkspaceMember[] {
  db.current.members[id] ??= [{ principal: caller.principal, roles: ["WORKSPACE_ADMIN"] }];
  return db.current.members[id];
}

function levelIn(id: string, principal: string) {
  const roles = membersOf(id).find((m) => m.principal === principal)?.roles ?? [];
  return roles.includes("WORKSPACE_ADMIN") ? ("WORKSPACE_ADMIN" as const) : ("MEMBER" as const);
}

export function groupId(name: string): string {
  db.current.groupIds[name] ??= crypto.randomUUID();
  return db.current.groupIds[name];
}

function group(name: string): ScimGroup {
  return {
    schemas: ["urn:ietf:params:scim:schemas:core:2.0:Group"],
    id: groupId(name),
    displayName: name,
    members: (db.current.groupMembers[name] ?? []).map((value) => ({ value })),
    ...(identity.current.accountAdminGroups.includes(name) ? { roles: [{ value: "account_admin" as const }] } : {}),
  };
}

function groupById(id: string): string | undefined {
  return db.current.groups.find((name) => groupId(name) === id);
}

function memberValues(value: unknown): string[] {
  return Array.isArray(value) ? value.map((m) => String((m as { value: unknown }).value)) : [];
}

export const fakeAccountHandlers = [
  http.get(`${LAKE}/me`, () =>
    HttpResponse.json({
      id: "00000000-0000-4000-8000-00000000000a",
      name: caller.principal,
      account_admin: isAdmin(),
      deployment_mode: db.current.account.deployment_mode ?? "saas",
      workspace_id: db.current.workspaces[0]?.id,
      workspaces: db.current.workspaces.map((w) => ({ id: w.id, name: w.name, level: levelIn(w.id, caller.principal) })),
      groups: db.current.groups.filter((name) => db.current.groupMembers[name]?.includes(caller.principal)),
      ...(db.current.products ? { products: db.current.products } : {}),
    }),
  ),
  http.get(`${LAKE}/account/workspaces`, () => {
    if (!isAdmin()) return error(403, "PERMISSION_DENIED", "account admins only");
    return HttpResponse.json({
      workspaces: db.current.workspaces.map((w) => {
        const rows = membersOf(w.id);
        return { ...w, member_count: rows.length, admin_count: rows.filter((m) => m.roles.includes("WORKSPACE_ADMIN")).length };
      }),
    });
  }),
  http.get(`${LAKE}/account/workspaces/:id/members`, ({ params }) => {
    const id = String(params.id);
    if (!isAdmin()) return error(403, "PERMISSION_DENIED", "account admins only");
    if (!db.current.workspaces.some((w) => w.id === id)) return error(404, "NOT_FOUND", "no such workspace");
    return HttpResponse.json({ members: membersOf(id) });
  }),
  http.get(`${LAKE}/account/data-planes`, () =>
    isAdmin() ? HttpResponse.json(db.current.dataPlanes) : error(403, "PERMISSION_DENIED", "account admins only"),
  ),
  http.get(`${LAKE}/workspaces/:id/members`, ({ params }) => {
    const id = String(params.id);
    if (!membersOf(id).some((m) => m.principal === caller.principal)) return error(403, "PERMISSION_DENIED", "not a member");
    return HttpResponse.json({ members: membersOf(id) });
  }),
  http.patch(`${LAKE}/workspaces/:id/members`, async ({ params, request }) => {
    const id = String(params.id);
    if (!isAdmin() && levelIn(id, caller.principal) !== "WORKSPACE_ADMIN") return error(403, "PERMISSION_DENIED", "workspace admins only");
    const { changes } = (await request.json()) as { changes: PermissionsChange[] };
    const list = membersOf(id);
    for (const change of changes) {
      const entry = list.find((m) => m.principal === change.principal) ?? { principal: change.principal, roles: [] };
      if (!list.includes(entry)) list.push(entry);
      const roles = new Set<string>([...entry.roles, ...(change.add ?? [])]);
      for (const role of change.remove ?? []) roles.delete(role);
      entry.roles = [...roles] as WorkspaceMember["roles"];
    }
    db.current.members[id] = list.filter((m) => m.roles.length > 0).sort((a, b) => a.principal.localeCompare(b.principal));
    return HttpResponse.json({ members: db.current.members[id] });
  }),
  http.get(GROUPS, () => {
    const names = [...db.current.groups].sort();
    return HttpResponse.json({
      schemas: ["urn:ietf:params:scim:api:messages:2.0:ListResponse"],
      totalResults: names.length,
      startIndex: 1,
      itemsPerPage: names.length,
      Resources: names.map(group),
    });
  }),
  http.post(GROUPS, async ({ request }) => {
    if (!isAdmin()) return scimError(403, "PERMISSION_DENIED: account admins only");
    const { displayName } = (await request.json()) as { displayName: string };
    if (db.current.groups.includes(displayName)) return scimError(409, `ALREADY_EXISTS: group ${displayName} exists`);
    db.current.groups.push(displayName);
    return HttpResponse.json(group(displayName), { status: 201 });
  }),
  http.get(`${GROUPS}/:id`, ({ params }) => {
    const name = groupById(String(params.id));
    return name ? HttpResponse.json(group(name)) : scimError(404, "NOT_FOUND: no such group");
  }),
  http.patch(`${GROUPS}/:id`, async ({ params, request }) => {
    if (!isAdmin()) return scimError(403, "PERMISSION_DENIED: account admins only");
    const name = groupById(String(params.id));
    if (!name) return scimError(404, "NOT_FOUND: no such group");
    const body = (await request.json()) as ScimPatchOp;
    const refused = checkScimPatch(`Groups/${String(params.id)}`, body, identity.current.accountAdminGroups.includes(name));
    if (refused) return refused;
    const admin = accountAdminFrom(body);
    const others = identity.current.accountAdminGroups.filter((g) => g !== name);
    if (admin !== undefined) identity.current.accountAdminGroups = admin ? [...others, name] : others;
    let members = db.current.groupMembers[name] ?? [];
    for (const op of body.Operations) {
      if (op.path === "roles") continue;
      const kind = op.op.toLowerCase();
      const single = /^members\[value eq "(.*)"\]$/.exec(op.path ?? "");
      if (kind === "add") members = [...new Set([...members, ...memberValues(op.value)])];
      else if (kind === "remove" && single) members = members.filter((m) => m !== single[1]);
      else if (kind === "remove") members = members.filter((m) => !memberValues(op.value).includes(m));
    }
    db.current.groupMembers[name] = members;
    return HttpResponse.json(group(name));
  }),
  http.delete(`${GROUPS}/:id`, ({ params }) => {
    if (!isAdmin()) return scimError(403, "PERMISSION_DENIED: account admins only");
    const name = groupById(String(params.id));
    if (!name) return scimError(404, "NOT_FOUND: no such group");
    db.current.groups = db.current.groups.filter((g) => g !== name);
    delete db.current.groupMembers[name];
    return new HttpResponse(null, { status: 204 });
  }),
];
