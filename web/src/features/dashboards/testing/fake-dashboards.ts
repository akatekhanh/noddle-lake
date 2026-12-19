// MSW handlers for the dashboards API (openapi "Phase 15 (P15c)") in the
// feature's tests: a store of dashboards with an ACL per principal, the
// draft hidden below CAN_RUN, publish copying the draft. Tests install them
// with server.use(...fakeDashboardHandlers) and reset with resetDashboards().
import { http, HttpResponse } from "msw";
import { caller } from "@/test/msw/fake-metastore";
import type { Dashboard, DashboardLevel, Definition } from "../api";
import { LADDER } from "../model";

const BASE = "*/api/1.0/lake/dashboards";

type Stored = { id: string; owner: string; draft: Definition; published: { definition: Definition; published_at: number; published_by: string } | null; acl: Record<string, DashboardLevel>; updated_at: number };

export const dashboardStore: { items: Stored[]; updates: Definition[]; publishes: string[] } = { items: [], updates: [], publishes: [] };

export function resetDashboards() {
  dashboardStore.items = [];
  dashboardStore.updates = [];
  dashboardStore.publishes = [];
}

export function seedDashboard(draft: Definition, extra: Partial<Stored> = {}): Stored {
  const d: Stored = { id: crypto.randomUUID(), owner: "ann", draft, published: null, acl: {}, updated_at: 1_700_000_000_000, ...extra };
  dashboardStore.items.push(d);
  return d;
}

function levelOf(d: Stored): DashboardLevel | null {
  if (d.owner === caller.principal) return "IS_OWNER";
  return d.acl[caller.principal] ?? null;
}

const at = (level: DashboardLevel | null, wanted: DashboardLevel) => level !== null && LADDER.indexOf(level) >= LADDER.indexOf(wanted);

function view(d: Stored): Dashboard {
  const level = levelOf(d);
  const seesDraft = at(level, "CAN_RUN");
  return {
    id: d.id,
    title: seesDraft || !d.published ? d.draft.title : d.published.definition.title,
    owner: d.owner,
    caller_level: level,
    draft: seesDraft ? d.draft : null,
    published: d.published,
    has_unpublished_changes: !d.published || JSON.stringify(d.published.definition) !== JSON.stringify(d.draft),
    next_refresh_at: null,
    created_at: d.updated_at,
    created_by: d.owner,
    updated_at: d.updated_at,
    updated_by: d.owner,
  };
}

const fail = (status: number, code: string, message: string) => HttpResponse.json({ error_code: code, message: `${code}: ${message}` }, { status });

function find(id: string, wanted: DashboardLevel): Stored | Response {
  const d = dashboardStore.items.find((x) => x.id === id);
  const level = d ? levelOf(d) : null;
  if (!d || !level) return fail(404, "NOT_FOUND", "dashboard not found");
  if (!at(level, wanted)) return fail(403, "PERMISSION_DENIED", `you do not have ${wanted} on this dashboard.`);
  return d;
}

export const fakeDashboardHandlers = [
  http.get(BASE, () => {
    const visible = dashboardStore.items.filter((d) => levelOf(d) !== null).map(view);
    return HttpResponse.json({
      dashboards: visible.map((d) => ({ id: d.id, title: d.title, owner: d.owner, caller_level: d.caller_level, warehouse_id: null, published_at: d.published?.published_at ?? null, has_unpublished_changes: d.has_unpublished_changes, updated_at: d.updated_at })),
      next_page_token: null,
    });
  }),
  http.post(BASE, async ({ request }) => {
    const draft = (await request.json()) as Definition;
    const d = seedDashboard(draft, { owner: caller.principal });
    return HttpResponse.json(view(d), { status: 201 });
  }),
  http.get(`${BASE}/:id`, ({ params }) => {
    const d = find(String(params.id), "CAN_VIEW");
    return d instanceof Response ? d : HttpResponse.json(view(d));
  }),
  http.put(`${BASE}/:id`, async ({ params, request }) => {
    const d = find(String(params.id), "CAN_EDIT");
    if (d instanceof Response) return d;
    d.draft = (await request.json()) as Definition;
    dashboardStore.updates.push(d.draft);
    return HttpResponse.json(view(d));
  }),
  http.post(`${BASE}/:id/publish`, ({ params }) => {
    const d = find(String(params.id), "CAN_EDIT");
    if (d instanceof Response) return d;
    d.published = { definition: structuredClone(d.draft), published_at: 1_700_000_100_000, published_by: caller.principal };
    dashboardStore.publishes.push(d.id);
    return HttpResponse.json(view(d));
  }),
  http.delete(`${BASE}/:id`, ({ params }) => {
    const d = find(String(params.id), "CAN_MANAGE");
    if (d instanceof Response) return d;
    dashboardStore.items = dashboardStore.items.filter((x) => x.id !== d.id);
    return new HttpResponse(null, { status: 204 });
  }),
];
