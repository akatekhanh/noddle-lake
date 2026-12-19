import type { QueryClient } from "@tanstack/react-query";
import { metricViewQuery } from "@/features/catalog/metric-view/queries";
import { qualified } from "@/features/catalog/metric-view/sample-query";
import { sqlIdent } from "@/features/catalog/metric-view/draft";
import { METRIC_VIEW_TYPE, type MetricViewSpec } from "@/lib/api/endpoints/metric-views";
import { tableQuery } from "./access/table-access";

// The statement a new SQL tab opens for a catalog object (?table= from the
// Catalog explorer, Query in the schema browser). A metric view answers no
// `select *` - its measures are read only through MEASURE() - so it opens
// on its first dimension and first measure, grouped (business-spec
// metric_views: GROUP BY ALL).

export const SAMPLE_LIMIT = 100;

/** `select * from <name> limit 100`, for tables and views. */
export function tableSample(fullName: string): string {
  return `select * from ${fullName} limit ${SAMPLE_LIMIT}`;
}

/**
 * `SELECT <first dimension>, MEASURE(<first measure>) FROM <view> GROUP BY ALL LIMIT 100`;
 * either part may be missing. Null when the view has neither.
 */
export function metricViewSample(fullName: string, spec: Pick<MetricViewSpec, "dimensions" | "measures">): string | null {
  const dimension = spec.dimensions[0];
  const measure = spec.measures[0];
  const columns = [...(dimension ? [sqlIdent(dimension.name)] : []), ...(measure ? [`MEASURE(${sqlIdent(measure.name)})`] : [])];
  if (columns.length === 0) return null;
  const group = dimension ? " GROUP BY ALL" : "";
  return `SELECT ${columns.join(", ")} FROM ${qualified(fullName)}${group} LIMIT ${SAMPLE_LIMIT}`;
}

/**
 * The sample statement for `fullName`: a metric view's from its definition
 * (both answers come from the caches the catalog page and the editor
 * share), else - a table, or anything that cannot be read - `select *`.
 */
export async function sampleStatement(client: QueryClient, fullName: string): Promise<string> {
  try {
    const table = await client.fetchQuery(tableQuery(fullName));
    if (table.table_type !== METRIC_VIEW_TYPE) return tableSample(fullName);
    const view = await client.fetchQuery(metricViewQuery(fullName));
    return metricViewSample(fullName, view.spec) ?? tableSample(fullName);
  } catch {
    return tableSample(fullName);
  }
}
