import { http, unwrap } from "../client";
import type { components } from "../schema";

// Metric views (business-spec metric_views, Phase 15): a semantic layer of
// dimensions and measures over catalog tables, kept as a table entry with
// table_type METRIC_VIEW. Grants use the table securable type
// (endpoints/permissions with type "table").

type Schemas = components["schemas"];

export type MetricView = Schemas["MetricView"];
export type MetricViewSpec = Schemas["MetricViewSpec"];
export type MetricViewField = Schemas["MetricViewField"];
export type MetricViewJoin = Schemas["MetricViewJoin"];
export type MetricViewProblem = Schemas["MetricViewProblem"];
export type MetricViewValidation = Schemas["MetricViewValidation"];
export type CreateMetricView = Schemas["CreateMetricView"];
export type UpdateMetricView = Schemas["UpdateMetricView"];

/** The table_type of a metric view in listTables / getTable. */
export const METRIC_VIEW_TYPE = "METRIC_VIEW";

/** A schema's metric views the caller may see, with their parsed definitions. */
export async function listMetricViews(catalog: string, schema: string): Promise<MetricView[]> {
  const data = unwrap(await http().GET("/2.1/unity-catalog/metric-views", { params: { query: { catalog_name: catalog, schema_name: schema } } }));
  return data.metric_views;
}

/** One metric view (READ METADATA): its YAML, parsed definition and sources. */
export async function getMetricView(fullName: string): Promise<MetricView> {
  return unwrap(await http().GET("/2.1/unity-catalog/metric-views/{full_name}", { params: { path: { full_name: fullName } } }));
}

/** Needs CREATE TABLE on the schema and SELECT on every source; the creator owns it. */
export async function createMetricView(body: CreateMetricView): Promise<MetricView> {
  return unwrap(await http().POST("/2.1/unity-catalog/metric-views", { body }));
}

/** Checks a definition without saving: every problem with its YAML path. */
export async function validateMetricView(definition: string): Promise<MetricViewValidation> {
  return unwrap(await http().POST("/2.1/unity-catalog/metric-views/validate", { body: { definition } }));
}

/** Needs MANAGE (and SELECT on every source of a new definition). */
export async function updateMetricView(fullName: string, body: UpdateMetricView): Promise<MetricView> {
  return unwrap(await http().PATCH("/2.1/unity-catalog/metric-views/{full_name}", { params: { path: { full_name: fullName } }, body }));
}

/** Needs MANAGE; its sources are not touched. */
export async function deleteMetricView(fullName: string): Promise<void> {
  unwrap(await http().DELETE("/2.1/unity-catalog/metric-views/{full_name}", { params: { path: { full_name: fullName } } }));
}
