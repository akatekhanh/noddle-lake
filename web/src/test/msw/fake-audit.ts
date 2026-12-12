// MSW handlers for the audit log and the system tables over the fake db:
// listAuditEvents (ACCOUNT_ADMIN), listWorkspaceAuditEvents (WORKSPACE_ADMIN
// of that workspace, or an account admin) and listSystemTables, with the
// real filters, newest-first order, offset page tokens and error shape.
import { http, HttpResponse } from "msw";
import type { AuditEvent } from "@/lib/api/types";
import { db } from "./fake-db";
import { caller } from "./fake-metastore";

const LAKE = "*/api/1.0/lake";

function error(status: number, code: string, message: string) {
  return HttpResponse.json({ error_code: code, message: `${code}: ${message}` }, { status });
}

const isAccountAdmin = () => db.current.accountAdmins.includes(caller.principal);

function isWorkspaceAdmin(id: string): boolean {
  const members = db.current.members[id];
  if (!members) return true;
  return members.some((m) => m.principal === caller.principal && m.roles.includes("WORKSPACE_ADMIN"));
}

function matches(event: AuditEvent, query: URLSearchParams, workspaceId: string | null): boolean {
  const start = query.get("start_time");
  const end = query.get("end_time");
  const outcome = query.get("outcome");
  if (workspaceId && event.workspace_id !== workspaceId) return false;
  if (query.get("principal") && event.principal !== query.get("principal")) return false;
  if (query.get("action") && event.action !== query.get("action")) return false;
  if (outcome === "success" && event.status_code >= 400) return false;
  if (outcome === "failure" && event.status_code < 400) return false;
  if (start && event.event_time < Number(start)) return false;
  if (end && event.event_time >= Number(end)) return false;
  return true;
}

function page(request: Request, workspaceId: string | null) {
  const query = new URL(request.url).searchParams;
  db.current.auditQueries.push(query);
  const max = Number(query.get("max_results") ?? "") || 100;
  const offset = Number(query.get("page_token") ?? "0");
  if (!Number.isInteger(offset) || offset < 0) return error(400, "INVALID_PARAMETER_VALUE", "bad page_token");
  const rows = db.current.auditEvents
    .filter((event) => matches(event, query, workspaceId))
    .sort((a, b) => b.event_time - a.event_time || (a.event_id < b.event_id ? 1 : -1));
  const next = offset + max < rows.length ? String(offset + max) : undefined;
  return HttpResponse.json({ events: rows.slice(offset, offset + max), next_page_token: next });
}

export const fakeAuditHandlers = [
  http.get(`${LAKE}/audit-events`, ({ request }) => {
    if (!isAccountAdmin()) return error(403, "PERMISSION_DENIED", "account admins only");
    return page(request, new URL(request.url).searchParams.get("workspace_id"));
  }),
  http.get(`${LAKE}/workspaces/:id/audit-events`, ({ params, request }) => {
    const id = String(params.id);
    if (!isAccountAdmin() && !isWorkspaceAdmin(id)) return error(403, "PERMISSION_DENIED", "workspace admins only");
    return page(request, id);
  }),
  http.get(`${LAKE}/system-tables`, () =>
    isAccountAdmin() ? HttpResponse.json(db.current.systemTables) : error(403, "PERMISSION_DENIED", "account admins only"),
  ),
];
