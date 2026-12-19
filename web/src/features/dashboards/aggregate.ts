import type { QueryResult } from "@/lib/gateway/run-query";
import type { Agg, Encodings } from "./api";

// Client-side shaping of a dataset's rows for a widget: y values grouped by
// x (and the color column), combined with the widget's aggregation. One
// query per dataset and filter values feeds every widget of that dataset.

export type XKind = "number" | "time" | "category";
export type XValue = number | string;

export type Series = { key: string; label: string; values: (number | null)[] };
export type ChartData = { xKind: XKind; xs: XValue[]; series: Series[]; folded: number };

/** Series past this many fold into "Other" (categorical hues are never generated). */
export const MAX_SERIES = 7;
/** Pie slices past this many fold into "Other" (the same slots as series). */
export const MAX_SLICES = MAX_SERIES;
export const OTHER = "Other";

const NUMERIC = /^(TINYINT|SMALLINT|INTEGER|INT|BIGINT|HUGEINT|UTINYINT|USMALLINT|UINTEGER|UBIGINT|UHUGEINT|FLOAT|REAL|DOUBLE|DECIMAL|NUMERIC)/i;
const TEMPORAL = /^(DATE|TIMESTAMP|TIME)/i;

export function isNumericType(type: string | undefined): boolean {
  return NUMERIC.test(type ?? "");
}

export function columnKind(type: string | undefined): XKind {
  if (isNumericType(type)) return "number";
  if (TEMPORAL.test(type ?? "")) return "time";
  return "category";
}

/** A cell as a number, or null (never NaN). */
export function toNumber(v: unknown): number | null {
  if (typeof v === "number") return Number.isFinite(v) ? v : null;
  if (typeof v === "bigint") return Number(v);
  if (typeof v === "string" && v.trim() !== "") {
    const n = Number(v);
    return Number.isFinite(n) ? n : null;
  }
  if (typeof v === "boolean") return v ? 1 : 0;
  return null;
}

function toX(v: unknown, kind: XKind): XValue | null {
  if (v === null || v === undefined) return null;
  if (kind === "number") return toNumber(v);
  if (kind === "time") {
    const ms = typeof v === "number" ? v : Date.parse(String(v));
    return Number.isFinite(ms) ? ms : null;
  }
  return String(v);
}

/** Combines the raw values of one group; count counts rows (nulls included when there is no y). */
export function combine(values: (number | null)[], agg: Agg, rows: number): number | null {
  if (agg === "count") return rows;
  const nums = values.filter((v): v is number => v !== null);
  if (nums.length === 0) return null;
  switch (agg) {
    case "sum":
      return nums.reduce((a, b) => a + b, 0);
    case "avg":
      return nums.reduce((a, b) => a + b, 0) / nums.length;
    case "min":
      return Math.min(...nums);
    case "max":
      return Math.max(...nums);
    default:
      // none: the first value of the group (datasets usually arrive aggregated).
      return nums[0]!;
  }
}

function indexOf(result: QueryResult, name: string | null | undefined): number {
  return name ? result.columns.findIndex((c) => c.name === name) : -1;
}

type Group = { values: (number | null)[]; rows: number };

/**
 * Series for a line, area or bar widget. With a color column each of its
 * values is a series (in first-seen order, the tail folded into Other);
 * without one each y column is a series.
 */
export function toChartData(result: QueryResult, enc: Encodings): ChartData {
  const xi = indexOf(result, enc.x);
  const xKind = xi >= 0 ? columnKind(result.columns[xi]?.type) : "category";
  const ys = (enc.y ?? []).map((name) => ({ name, i: indexOf(result, name) })).filter((y) => y.i >= 0);
  const ci = indexOf(result, enc.color);
  const agg = enc.agg ?? "none";
  const yCols = ys.length > 0 ? ys : agg === "count" ? [{ name: "count", i: -1 }] : [];

  const xs: XValue[] = [];
  const seenX = new Map<XValue, number>();
  const seriesOrder: string[] = [];
  const groups = new Map<string, Map<number, Group>>();
  for (const row of result.rows) {
    const x = xi >= 0 ? toX(row[xi], xKind) : "All";
    if (x === null) continue;
    if (!seenX.has(x)) {
      seenX.set(x, xs.length);
      xs.push(x);
    }
    const xIndex = seenX.get(x)!;
    for (const y of yCols) {
      const key = ci >= 0 ? String(row[ci] ?? "null") : y.name;
      if (!groups.has(key)) {
        groups.set(key, new Map());
        seriesOrder.push(key);
      }
      const byX = groups.get(key)!;
      const g = byX.get(xIndex) ?? { values: [], rows: 0 };
      g.values.push(y.i >= 0 ? toNumber(row[y.i]) : null);
      g.rows += 1;
      byX.set(xIndex, g);
    }
  }

  const kept = seriesOrder.length > MAX_SERIES ? seriesOrder.slice(0, MAX_SERIES - 1) : seriesOrder;
  const folded = seriesOrder.length - kept.length;
  const build = (keys: string[]): (number | null)[] =>
    xs.map((_, xIndex) => {
      const merged: Group = { values: [], rows: 0 };
      for (const k of keys) {
        const g = groups.get(k)?.get(xIndex);
        if (g) {
          merged.values.push(...g.values);
          merged.rows += g.rows;
        }
      }
      return merged.rows === 0 ? null : combine(merged.values, agg, merged.rows);
    });
  const series: Series[] = kept.map((key) => ({ key, label: key, values: build([key]) }));
  if (folded > 0) series.push({ key: OTHER, label: OTHER, values: build(seriesOrder.slice(kept.length)) });

  // Numbers and times plot in order; categories keep the dataset's order.
  if (xKind !== "category") {
    const order = xs.map((x, i) => ({ x: x as number, i })).sort((a, b) => a.x - b.x);
    return {
      xKind,
      xs: order.map((o) => o.x),
      series: series.map((s) => ({ ...s, values: order.map((o) => s.values[o.i] ?? null) })),
      folded,
    };
  }
  return { xKind, xs, series, folded };
}

/** The single number of a counter widget: the first y over every row. */
export function toKpi(result: QueryResult, enc: Encodings): number | null {
  const agg = enc.agg ?? "none";
  if (agg === "count") return result.rows.length;
  const yi = indexOf(result, enc.y?.[0]);
  if (yi < 0) return null;
  return combine(
    result.rows.map((r) => toNumber(r[yi])),
    agg,
    result.rows.length,
  );
}

export type Slice = { label: string; value: number };

/** Pie slices: the first y by x, largest first, past MAX_SLICES folded into Other; negatives dropped. */
export function toSlices(result: QueryResult, enc: Encodings): Slice[] {
  const data = toChartData(result, { ...enc, color: null, y: (enc.y ?? []).slice(0, 1) });
  const first = data.series[0];
  if (!first) return [];
  const slices = data.xs
    .map((x, i) => ({ label: String(x), value: first.values[i] ?? 0 }))
    .filter((s) => s.value > 0)
    .sort((a, b) => b.value - a.value);
  if (slices.length <= MAX_SLICES) return slices;
  const head = slices.slice(0, MAX_SLICES - 1);
  const rest = slices.slice(MAX_SLICES - 1).reduce((a, s) => a + s.value, 0);
  return [...head, { label: OTHER, value: rest }];
}
