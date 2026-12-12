// MSW handlers that behave like a small metastore over the fake db: enough
// for list/detail/grant/binding/policy flows, with the real error shape.
import { http, HttpResponse } from "msw";
import type { PermissionsChange, TablePolicies, UpdateWorkspaceBindings } from "@/lib/api/types";
import { db, emptyDb } from "./fake-db";
import { platformCaller, workspaceCreateRefusal } from "./fake-tenancy";

export function resetFakeMetastore() {
  db.current = emptyDb();
  caller.principal = "ann";
  platformCaller.principal = "staff";
}

const UC = "*/api/2.1/unity-catalog";
const LAKE = "*/api/1.0/lake";

function error(status: number, code: string, message: string) {
  return HttpResponse.json({ error_code: code, message: `${code}: ${message}` }, { status });
}

function policiesOf(fullName: string): TablePolicies {
  db.current.policies[fullName] ??= { table_id: "t", full_name: fullName, row_filter: null, column_masks: [] };
  return db.current.policies[fullName];
}

const ALLOWED_EXPRESSION = /^[^;]*$/;
function invalidExpression(expression: string): boolean {
  return !ALLOWED_EXPRESSION.test(expression) || /\bselect\b/i.test(expression);
}

/** The test principal the fake metastore treats as the caller. */
export const caller = { principal: "ann" };

export const fakeMetastoreHandlers = [
  http.all("*/api/*", ({ request }) => {
    db.current.requests.push({ path: new URL(request.url).pathname, workspace: request.headers.get("x-lake-workspace") });
    return undefined;
  }),
  http.post(`${LAKE}/workspaces`, async ({ request }) => {
    const body = (await request.json()) as { name: string; data_plane_id?: string };
    const { name } = body;
    db.current.workspaceCreates.push(body);
    const refusal = workspaceCreateRefusal(body);
    if (refusal) return error(refusal.status, refusal.code, refusal.message);
    if (db.current.workspaces.some((w) => w.name === name)) return error(409, "ALREADY_EXISTS", `workspace ${name} exists`);
    db.current.workspacesCreatedLast24h += 1;
    const workspace = { id: crypto.randomUUID(), name, deployment_name: `${name.toLowerCase().replaceAll("_", "-")}-test01`, created_at: 3, created_by: caller.principal };
    db.current.workspaces.push(workspace);
    db.current.members[workspace.id] = [{ principal: caller.principal, roles: ["WORKSPACE_ADMIN"] }];
    return HttpResponse.json(workspace);
  }),
  http.get(`${UC}/catalogs`, () => HttpResponse.json({ catalogs: db.current.catalogs })),
  http.post(`${UC}/catalogs`, async ({ request }) => {
    const body = (await request.json()) as { name: string; comment?: string };
    if (db.current.catalogs.some((c) => c.name === body.name)) return error(409, "ALREADY_EXISTS", `catalog ${body.name} exists`);
    const catalog = { id: crypto.randomUUID(), name: body.name, comment: body.comment ?? null, owner: "ann", created_at: 1, isolation_mode: "OPEN" as const };
    db.current.catalogs.push(catalog);
    return HttpResponse.json(catalog);
  }),
  http.get(`${UC}/catalogs/:name`, ({ params }) => {
    const catalog = db.current.catalogs.find((c) => c.name === params.name);
    return catalog ? HttpResponse.json(catalog) : error(404, "NOT_FOUND", "no such catalog");
  }),
  http.patch(`${UC}/catalogs/:name`, async ({ params, request }) => {
    const catalog = db.current.catalogs.find((c) => c.name === params.name);
    if (!catalog) return error(404, "NOT_FOUND", "no such catalog");
    Object.assign(catalog, await request.json());
    return HttpResponse.json(catalog);
  }),
  // deleteCatalog: the server's preconditions (system, instance catalog, non-empty managed without force).
  http.delete(`${UC}/catalogs/:name`, ({ params, request }) => {
    const name = String(params.name);
    const catalog = db.current.catalogs.find((c) => c.name === name);
    if (!catalog) return error(404, "NOT_FOUND", "no such catalog");
    const force = new URL(request.url).searchParams.get("force") === "true";
    if (catalog.catalog_type === "SYSTEM_CATALOG") return error(400, "FAILED_PRECONDITION", "the system catalog is read-only");
    const foreign = catalog.catalog_type === "FOREIGN_CATALOG";
    if (foreign && !catalog.connection_name) return error(400, "FAILED_PRECONDITION", `catalog ${name} is dropped with its database instance`);
    const nonEmpty = db.current.schemas.some((s) => s.catalog_name === name);
    if (!foreign && nonEmpty && !force) return error(400, "FAILED_PRECONDITION", `catalog ${name} is not empty; use force to drop its contents`);
    db.current.catalogs = db.current.catalogs.filter((c) => c.name !== name);
    db.current.schemas = db.current.schemas.filter((s) => s.catalog_name !== name);
    db.current.tables = db.current.tables.filter((t) => t.catalog_name !== name);
    return HttpResponse.json({});
  }),
  http.get(`${UC}/bindings/catalog/:name`, ({ params }) => HttpResponse.json({ bindings: db.current.bindings[String(params.name)] ?? [] })),
  http.patch(`${UC}/bindings/catalog/:name`, async ({ params, request }) => {
    const body = (await request.json()) as UpdateWorkspaceBindings;
    const key = String(params.name);
    let list = (db.current.bindings[key] ?? []).filter((b) => !body.remove?.some((r) => r.workspace_id === b.workspace_id));
    for (const add of body.add ?? []) {
      list = list.filter((b) => b.workspace_id !== add.workspace_id);
      list.push({ workspace_id: add.workspace_id, binding_type: add.binding_type ?? "BINDING_TYPE_READ_WRITE" });
    }
    db.current.bindings[key] = list;
    return HttpResponse.json({ bindings: list });
  }),
  http.get(`${UC}/schemas`, ({ request }) => {
    const catalog = new URL(request.url).searchParams.get("catalog_name");
    return HttpResponse.json({ schemas: db.current.schemas.filter((s) => s.catalog_name === catalog) });
  }),
  http.post(`${UC}/schemas`, async ({ request }) => {
    const body = (await request.json()) as { name: string; catalog_name: string };
    const schema = { name: body.name, catalog_name: body.catalog_name, full_name: `${body.catalog_name}.${body.name}`, owner: "ann", created_at: 1 };
    db.current.schemas.push(schema);
    return HttpResponse.json(schema);
  }),
  http.get(`${UC}/tables`, ({ request }) => {
    const query = new URL(request.url).searchParams;
    const tables = db.current.tables.filter((t) => t.catalog_name === query.get("catalog_name") && t.schema_name === query.get("schema_name"));
    return HttpResponse.json({ tables });
  }),
  http.get(`${UC}/tables/:fullName`, ({ params }) => {
    const table = db.current.tables.find((t) => `${t.catalog_name}.${t.schema_name}.${t.name}` === params.fullName);
    return table ? HttpResponse.json(table) : error(404, "NOT_FOUND", "no such table");
  }),
  http.get(`${UC}/permissions/:type/:fullName`, ({ params }) =>
    HttpResponse.json({ privilege_assignments: db.current.grants[`${params.type}:${params.fullName}`] ?? [] }),
  ),
  http.patch(`${UC}/permissions/:type/:fullName`, async ({ params, request }) => {
    const { changes } = (await request.json()) as { changes: PermissionsChange[] };
    const key = `${params.type}:${params.fullName}`;
    const list = db.current.grants[key] ?? [];
    for (const change of changes) {
      const entry = list.find((g) => g.principal === change.principal) ?? { principal: change.principal, privileges: [] };
      if (!list.includes(entry)) list.push(entry);
      entry.privileges = [...new Set([...entry.privileges, ...(change.add ?? [])])].filter((p) => !change.remove?.includes(p));
    }
    db.current.grants[key] = list.filter((g) => g.privileges.length > 0);
    return HttpResponse.json({ privilege_assignments: db.current.grants[key] });
  }),
  http.get(`${LAKE}/workspaces`, () => HttpResponse.json({ workspaces: db.current.workspaces })),
  http.get(`${LAKE}/tables/:fullName/policies`, ({ params }) => HttpResponse.json(policiesOf(String(params.fullName)))),
  http.put(`${LAKE}/tables/:fullName/row-filter`, async ({ params, request }) => {
    const { expression } = (await request.json()) as { expression: string };
    if (invalidExpression(expression)) return error(400, "INVALID_PARAMETER_VALUE", "subqueries are not allowed in a policy");
    const policies = policiesOf(String(params.fullName));
    policies.row_filter = { expression, updated_by: "ann", updated_at: 2 };
    return HttpResponse.json(policies);
  }),
  http.delete(`${LAKE}/tables/:fullName/row-filter`, ({ params }) => {
    const policies = policiesOf(String(params.fullName));
    policies.row_filter = null;
    return HttpResponse.json(policies);
  }),
  http.put(`${LAKE}/tables/:fullName/column-masks/:column`, async ({ params, request }) => {
    const { expression } = (await request.json()) as { expression: string };
    if (invalidExpression(expression)) return error(400, "INVALID_PARAMETER_VALUE", "subqueries are not allowed in a policy");
    const policies = policiesOf(String(params.fullName));
    const column = String(params.column);
    policies.column_masks = [...policies.column_masks.filter((m) => m.column !== column), { column, expression, updated_by: "ann", updated_at: 2 }];
    return HttpResponse.json(policies);
  }),
  http.delete(`${LAKE}/tables/:fullName/column-masks/:column`, ({ params }) => {
    const policies = policiesOf(String(params.fullName));
    policies.column_masks = policies.column_masks.filter((m) => m.column !== params.column);
    return HttpResponse.json(policies);
  }),
];
