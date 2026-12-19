// MSW handlers for the generic permissions API over workspace objects
// (business-spec permissions_api): GET with direct and inherited entries
// (workspace admins hold the top level; tests may seed parent-inherited
// entries), PUT replaces direct entries, PATCH only adds, permission-levels
// from the generated contract's workspace_objects.
import { http, HttpResponse } from "msw";
import { contract } from "@/generated/contract";
import type { ObjectAclEntry, ObjectPermissions } from "@/lib/api/types";
import { db } from "./fake-db";
import { membersOf } from "./fake-account";
import { caller } from "./fake-metastore";

const LAKE = "*/api/1.0/lake";

/** API object_type -> business-spec workspace_objects type. */
const SPEC_TYPE: Record<string, string> = {
  jobs: "job",
  workflows: "workflow",
  computes: "compute",
  "compute-policies": "compute_policy",
  "database-instances": "database_instance",
  "secret-scopes": "secret_scope",
  tokens: "tokens",
  "serving-endpoints": "serving_endpoint",
  "vector-search-endpoints": "vector_search_endpoint",
  dashboards: "dashboard",
};

type Direct = { principal: string; level: string };
type Inherited = { principal: string; level: string; from: string };

export type PermissionsState = {
  /** Direct entries by `${object_type}/${object_id}`. */
  direct: Record<string, Direct[]>;
  /** Extra inherited entries (a parent object) by the same key. */
  inherited: Record<string, Inherited[]>;
  /** Writes, in order: method and body. */
  writes: { method: "PUT" | "PATCH"; key: string; body: { access_control_list: Direct[] } }[];
};

export const permissions: { current: PermissionsState } = { current: emptyPermissions() };

export function emptyPermissions(): PermissionsState {
  return { direct: {}, inherited: {}, writes: [] };
}

export function resetFakePermissions() {
  permissions.current = emptyPermissions();
}

export function levelsOf(objectType: string): string[] {
  return [...(contract.workspaceObjects.find((o) => o.type === SPEC_TYPE[objectType])?.levels ?? [])];
}

/** The level that reads and changes an object's ACL. */
function manageLevel(objectType: string): string {
  return objectType === "secret-scopes" ? "MANAGE" : "CAN_MANAGE";
}

/** Seeds direct entries of an object (tests). */
export function seedObjectAcl(objectType: string, objectId: string, direct: Direct[], inherited: Inherited[] = []) {
  permissions.current.direct[`${objectType}/${objectId}`] = direct;
  permissions.current.inherited[`${objectType}/${objectId}`] = inherited;
}

/** The workspace of the request (X-Lake-Workspace names it), default the first. */
export function requestWorkspaceId(request: Request): string {
  const name = request.headers.get("x-lake-workspace");
  return (db.current.workspaces.find((w) => w.name === name) ?? db.current.workspaces[0])?.id ?? "";
}

/** Account admins and the workspace's WORKSPACE_ADMINs. */
export function isWorkspaceAdmin(workspaceId: string, principal = caller.principal): boolean {
  if (db.current.accountAdmins.includes(principal)) return true;
  return membersOf(workspaceId).some((m) => m.principal === principal && m.roles.includes("WORKSPACE_ADMIN"));
}

function principalType(name: string): ObjectAclEntry["principal_type"] {
  return name === "admins" || db.current.groups.includes(name) ? "group" : "user";
}

function aclOf(objectType: string, objectId: string, workspaceId: string): ObjectPermissions {
  const key = `${objectType}/${objectId}`;
  const byPrincipal = new Map<string, ObjectAclEntry>();
  const entry = (principal: string) => {
    let found = byPrincipal.get(principal);
    if (!found) {
      found = { principal, principal_type: principalType(principal), all_permissions: [] };
      byPrincipal.set(principal, found);
    }
    return found;
  };
  for (const d of permissions.current.direct[key] ?? []) entry(d.principal).all_permissions.push({ permission_level: d.level, inherited: false });
  for (const i of permissions.current.inherited[key] ?? []) {
    entry(i.principal).all_permissions.push({ permission_level: i.level, inherited: true, inherited_from_object: [i.from] });
  }
  entry("admins").all_permissions.push({ permission_level: manageLevel(objectType), inherited: true, inherited_from_object: [`workspaces/${workspaceId}/admins`] });
  return { object_type: objectType, object_id: objectId, access_control_list: [...byPrincipal.values()] };
}

function holds(objectType: string, objectId: string, level: string, principal = caller.principal): boolean {
  const ladder = levelsOf(objectType);
  const need = ladder.indexOf(level);
  return (permissions.current.direct[`${objectType}/${objectId}`] ?? []).some((d) => d.principal === principal && ladder.indexOf(d.level) >= need);
}

function error(status: number, code: string, message: string) {
  return HttpResponse.json({ error_code: code, message: `${code}: ${message}` }, { status });
}

/** null when the caller may read and change the ACL, else the refusal. */
function refusal(objectType: string, objectId: string, request: Request) {
  if (!SPEC_TYPE[objectType]) return error(400, "INVALID_PARAMETER_VALUE", `unknown object type ${objectType}`);
  if (isWorkspaceAdmin(requestWorkspaceId(request)) || holds(objectType, objectId, manageLevel(objectType))) return null;
  return error(403, "PERMISSION_DENIED", `you need ${manageLevel(objectType)} on this object`);
}

async function write(method: "PUT" | "PATCH", params: Record<string, unknown>, request: Request) {
  const objectType = String(params.objectType);
  const objectId = String(params.objectId);
  const refused = refusal(objectType, objectId, request);
  if (refused) return refused;
  const body = (await request.json()) as { access_control_list: { principal: string; permission_level: string }[] };
  const ladder = levelsOf(objectType);
  const bad = body.access_control_list.find((e) => !ladder.includes(e.permission_level) || e.permission_level === "IS_OWNER");
  if (bad) return error(400, "INVALID_PARAMETER_VALUE", `${bad.permission_level} is not a grantable level of ${objectType}`);
  const key = `${objectType}/${objectId}`;
  const entries = body.access_control_list.map((e) => ({ principal: e.principal, level: e.permission_level }));
  permissions.current.writes.push({ method, key, body: { access_control_list: entries } });
  const owner = (permissions.current.direct[key] ?? []).filter((d) => d.level === "IS_OWNER");
  if (method === "PUT") {
    permissions.current.direct[key] = [...owner, ...entries];
  } else {
    const list = (permissions.current.direct[key] ??= []);
    for (const e of entries) if (!list.some((d) => d.principal === e.principal && d.level === e.level)) list.push(e);
  }
  return HttpResponse.json(aclOf(objectType, objectId, requestWorkspaceId(request)));
}

export const fakePermissionHandlers = [
  http.get(`${LAKE}/permissions/:objectType/:objectId/permission-levels`, ({ params }) => {
    const ladder = levelsOf(String(params.objectType));
    return HttpResponse.json({
      permission_levels: ladder.map((level, index) => ({
        permission_level: level,
        description: index === 0 ? `${level}: the first level.` : `${level}: includes ${ladder.slice(0, index).join(", ")}.`,
      })),
    });
  }),
  http.get(`${LAKE}/permissions/:objectType/:objectId`, ({ params, request }) => {
    const objectType = String(params.objectType);
    const objectId = String(params.objectId);
    return refusal(objectType, objectId, request) ?? HttpResponse.json(aclOf(objectType, objectId, requestWorkspaceId(request)));
  }),
  http.put(`${LAKE}/permissions/:objectType/:objectId`, ({ params, request }) => write("PUT", params, request)),
  http.patch(`${LAKE}/permissions/:objectType/:objectId`, ({ params, request }) => write("PATCH", params, request)),
];
