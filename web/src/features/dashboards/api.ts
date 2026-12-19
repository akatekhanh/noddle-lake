import { fetchAllPages, http, unwrap } from "@/lib/api/client";
import type { components } from "@/lib/api/schema";

// Dashboards of the calling workspace (business-spec dashboards, openapi
// "Phase 15 (P15c) - dashboards"). The definition is M1 and comes from the
// metastore; the rows a dashboard shows never do - datasets run in the
// browser against the query gateway (statement.ts, run-dataset.ts).

type Schemas = components["schemas"];

export type Dashboard = Schemas["Dashboard"];
export type DashboardSummary = Schemas["DashboardSummary"];
export type Definition = Schemas["DashboardDefinition"];
export type Dataset = Schemas["DashboardDataset"];
export type DatasetParameter = Schemas["DashboardParameter"];
export type ParameterType = DatasetParameter["type"];
export type Widget = Schemas["DashboardWidget"];
export type WidgetType = Widget["type"];
export type Encodings = Schemas["DashboardEncodings"];
export type Agg = Encodings["agg"];
export type Position = Widget["position"];
export type Page = Schemas["DashboardPage"];
export type DashboardFilter = Schemas["DashboardFilter"];
export type Refresh = Schemas["DashboardRefresh"];
/** The dashboard ACL ladder (business-spec workspace_objects dashboard). */
export type DashboardLevel = NonNullable<Dashboard["caller_level"]>;

export function listDashboards(): Promise<DashboardSummary[]> {
  return fetchAllPages(async (page_token) => {
    const data = unwrap(await http().GET("/1.0/lake/dashboards", { params: { query: { page_token } } }));
    return { items: data.dashboards, next: data.next_page_token ?? undefined };
  });
}

export async function createDashboard(body: Definition): Promise<Dashboard> {
  return unwrap(await http().POST("/1.0/lake/dashboards", { body }));
}

export async function getDashboard(id: string): Promise<Dashboard> {
  return unwrap(await http().GET("/1.0/lake/dashboards/{id}", { params: { path: { id } } }));
}

export async function updateDashboard(id: string, body: Definition): Promise<Dashboard> {
  return unwrap(await http().PUT("/1.0/lake/dashboards/{id}", { params: { path: { id } }, body }));
}

export async function deleteDashboard(id: string): Promise<void> {
  unwrap(await http().DELETE("/1.0/lake/dashboards/{id}", { params: { path: { id } } }));
}

export async function publishDashboard(id: string): Promise<Dashboard> {
  return unwrap(await http().POST("/1.0/lake/dashboards/{id}/publish", { params: { path: { id } } }));
}
