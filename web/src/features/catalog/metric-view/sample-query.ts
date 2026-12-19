import type { MetricViewSpec } from "@/lib/api/endpoints/metric-views";
import { sqlIdent } from "./draft";

// The Preview query of a metric view: its first dimensions as columns and
// its first measures through MEASURE(), grouped by every dimension
// (business-spec metric_views: dimensions as columns, measures only inside
// MEASURE(), GROUP BY ALL).

const SHOWN = 3;
export const PREVIEW_LIMIT = 100;

/** catalog.schema.name with each part quoted when needed. */
export function qualified(fullName: string): string {
  return fullName.split(".").map(sqlIdent).join(".");
}

/** The sample statement, or null when the view has no measure and no dimension to show. */
export function previewSql(fullName: string, spec: Pick<MetricViewSpec, "dimensions" | "measures">): string | null {
  const dimensions = spec.dimensions.slice(0, SHOWN).map((d) => sqlIdent(d.name));
  const measures = spec.measures.slice(0, SHOWN).map((m) => `MEASURE(${sqlIdent(m.name)})`);
  if (dimensions.length + measures.length === 0) return null;
  const group = dimensions.length > 0 ? " GROUP BY ALL" : "";
  return `SELECT ${[...dimensions, ...measures].join(", ")} FROM ${qualified(fullName)}${group} LIMIT ${PREVIEW_LIMIT}`;
}
