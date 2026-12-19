import type { QualityMonitorAlert } from "@/lib/api/endpoints/quality";
import type { QueryResult } from "@/lib/gateway/run-query";
import type { ChartData, Series } from "@/features/dashboards/aggregate";
import { toNumber } from "@/features/dashboards/aggregate";
import type { DatasetRequest } from "@/features/dashboards/statement";

// Statements over a monitor's metric tables and the shaping of their rows
// for the charts. They run on a SQL warehouse through the query gateway as
// the viewer (data_paths.quality_refresh, last step), like a dashboard
// dataset: SELECT on the metric tables is needed, and rows never pass
// through the control plane. Table names come from the monitor and are
// quoted part by part; every value (granularity, slice) is a bound named
// parameter, never spliced into the SQL text.

/** Rows a chart statement returns at most. */
export const ROW_CAP = 2000;

/** The whole-table slice ('' key and value). */
export const WHOLE_TABLE = { key: "", value: "" };

export type Slice = { key: string; value: string };
export type Selection = { granularity: string; slice: Slice };

/** catalog.schema.table as a quoted three-part name. */
export function quotedTable(fullName: string): string {
  return fullName
    .split(".")
    .map((part) => `"${part.replaceAll('"', '""')}"`)
    .join(".");
}

const filters = 'WHERE granularity = :g AND slice_key = :sk AND slice_value = :sv';

function bound(sql: string, sel: Selection): DatasetRequest {
  return {
    statement: sql,
    parameters: [
      { name: "g", value: sel.granularity },
      { name: "sk", value: sel.slice.key },
      { name: "sv", value: sel.slice.value },
    ],
  };
}

/** The granularities and slices the profile table holds. */
export function slicesRequest(profileTable: string): DatasetRequest {
  return {
    statement: `SELECT DISTINCT granularity, slice_key, slice_value FROM ${quotedTable(profileTable)} ORDER BY granularity, slice_key, slice_value LIMIT 500`,
  };
}

/** Profile rows of one granularity and slice, newest windows first (the cap keeps the latest; charts sort by window). */
export function profileRequest(profileTable: string, sel: Selection): DatasetRequest {
  const cols = ["window_start", "column_name", "metric_name", "data_type", '"count"', "null_fraction", "distinct_count", '"mean"', "p50", "top_values", '"value"'];
  return bound(`SELECT ${cols.join(", ")} FROM ${quotedTable(profileTable)} ${filters} ORDER BY window_start DESC, column_name, metric_name LIMIT ${ROW_CAP}`, sel);
}

/** Drift rows of one granularity and slice, newest windows first (the cap keeps the latest; charts sort by window). */
export function driftRequest(driftTable: string, sel: Selection): DatasetRequest {
  const cols = ["window_start", "column_name", "data_type", "drift_type", "psi", "js_distance", "chi_squared", "wasserstein", "ks", "mean_delta", "null_fraction_delta"];
  return bound(`SELECT ${cols.join(", ")} FROM ${quotedTable(driftTable)} ${filters} ORDER BY window_start DESC, column_name, drift_type LIMIT ${ROW_CAP}`, sel);
}

export type Row = Record<string, unknown>;

/** A result's rows as objects keyed by column name. */
export function rowsOf(result: QueryResult): Row[] {
  return result.rows.map((cells) => Object.fromEntries(result.columns.map((c, i) => [c.name, cells[i]])));
}

/** A warehouse timestamp ("2026-12-01 00:00:00", ISO, or epoch ms) as epoch ms in UTC. */
export function toMs(v: unknown): number | null {
  if (typeof v === "number") return Number.isFinite(v) ? v : null;
  if (typeof v !== "string" || v.trim() === "") return null;
  let text = v.trim().replace(" ", "T");
  if (!/(Z|[+-]\d{2}(:?\d{2})?)$/.test(text)) text += "Z";
  const ms = Date.parse(text);
  return Number.isFinite(ms) ? ms : null;
}

const text = (v: unknown) => (v === null || v === undefined ? "" : String(v));

/** Granularities and slices found, the whole table first. */
export function parseSlices(rows: Row[]): { granularities: string[]; slices: Slice[] } {
  const granularities = [...new Set(rows.map((r) => text(r.granularity)))].filter((g) => g !== "");
  const seen = new Map<string, Slice>();
  for (const r of rows) {
    const slice = { key: text(r.slice_key), value: text(r.slice_value) };
    seen.set(`${slice.key}\u0000${slice.value}`, slice);
  }
  const slices = [...seen.values()].sort((a, b) => (a.key === "" ? -1 : b.key === "" ? 1 : `${a.key}=${a.value}`.localeCompare(`${b.key}=${b.value}`)));
  return { granularities, slices };
}

export function sliceLabel(slice: Slice): string {
  return slice.key === "" ? "Whole table" : `${slice.key} = ${slice.value}`;
}

/** Monitored columns of the profile rows, with their data type. */
export function profiledColumns(rows: Row[]): { name: string; dataType: string }[] {
  const seen = new Map<string, string>();
  for (const r of rows) {
    const name = text(r.column_name);
    if (name === "" || name.startsWith(":")) continue;
    seen.set(name, text(r.data_type));
  }
  return [...seen.entries()].map(([name, dataType]) => ({ name, dataType })).sort((a, b) => a.name.localeCompare(b.name));
}

/** One line chart: x = window start, one series per (label, pick). */
export function windowChart(rows: Row[], series: { label: string; match: (r: Row) => boolean; value: (r: Row) => unknown }[]): ChartData {
  const xs = [...new Set(rows.map((r) => toMs(r.window_start)).filter((ms): ms is number => ms !== null))].sort((a, b) => a - b);
  const index = new Map(xs.map((x, i) => [x, i]));
  const out: Series[] = series.map((s) => {
    const values: (number | null)[] = xs.map(() => null);
    for (const r of rows) {
      if (!s.match(r)) continue;
      const at = index.get(toMs(r.window_start) ?? Number.NaN);
      if (at !== undefined) values[at] = toNumber(s.value(r));
    }
    return { key: s.label, label: s.label, values };
  });
  const kept = out.filter((s) => s.values.some((v) => v !== null));
  return { xKind: "time", xs, series: kept, folded: 0 };
}

export type TopValue = { value: string; count: number };

/** top_values JSON text, parsed defensively ([] when it is not the expected shape). */
export function parseTopValues(raw: unknown): TopValue[] {
  if (typeof raw !== "string" || raw.trim() === "") return [];
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.flatMap((item) => {
      if (!item || typeof item !== "object") return [];
      const { value, count } = item as { value?: unknown; count?: unknown };
      const n = toNumber(count);
      return n === null ? [] : [{ value: value === null || value === undefined ? "null" : String(value), count: n }];
    });
  } catch {
    return [];
  }
}

/** Drift metrics that apply to a column's data type. */
export function driftMetricsFor(dataType: string): string[] {
  const shared = ["mean_delta", "null_fraction_delta"];
  if (dataType === "categorical") return ["psi", "js_distance", "chi_squared", "null_fraction_delta"];
  if (dataType === "numeric") return ["psi", "ks", "wasserstein", ...shared];
  return ["null_fraction_delta"];
}

export type AlertHit = { alert: QualityMonitorAlert; windows: number };

/**
 * Alerts that name `metric` (for `column`, or for every column) and how
 * many windows of `chart` are past their threshold in any series.
 */
export function alertHits(alerts: QualityMonitorAlert[], metric: string, column: string | null, chart: ChartData): AlertHit[] {
  return alerts
    .filter((a) => a.metric === metric && (a.column === null || a.column === undefined || a.column === "" || a.column === column))
    .map((alert) => {
      let windows = 0;
      for (let i = 0; i < chart.xs.length; i += 1) {
        const past = chart.series.some((s) => {
          const v = s.values[i];
          return v !== null && v !== undefined && (alert.comparison === "gt" ? v > alert.threshold : v < alert.threshold);
        });
        if (past) windows += 1;
      }
      return { alert, windows };
    });
}
