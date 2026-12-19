"use client";

import { Table2 } from "lucide-react";
import { useState, type ReactNode } from "react";
import { Button, DataTable, EmptyState, type Column } from "@/components/kit";
import type { QueryResult } from "@/lib/gateway/run-query";
import { isNumericType, toChartData, toKpi, toSlices, type ChartData } from "../aggregate";
import type { Widget } from "../api";
import { widgetTitle } from "../model";
import { datasetErrorCue } from "../run-dataset";
import { formatValue, formatX } from "../scale";
import { CartesianChart } from "./cartesian-chart";
import { PieChart } from "./pie-chart";

// One widget on a page: its title, the chart (or counter, table, text) and
// a table view of what the chart plots, so no value depends on hover or
// color. Loading keeps the previous render faded; errors are cues, never
// raw engine text.

type Row = { key: string; cells: unknown[] };

function cellText(v: unknown): string {
  if (v === null || v === undefined) return "null";
  if (typeof v === "object") return JSON.stringify(v);
  return String(v);
}

/** A result as a kit table; `only` keeps those columns (empty: all). */
export function ResultTable({ result, only = [], label }: { result: QueryResult; only?: string[]; label: string }) {
  const indexes = result.columns.map((c, i) => ({ c, i })).filter(({ c }) => only.length === 0 || only.includes(c.name));
  const columns: Column<Row>[] = indexes.map(({ c, i }) => ({
    id: `${i}-${c.name}`,
    header: c.name,
    numeric: isNumericType(c.type),
    cell: (row) => cellText(row.cells[i]),
    sortValue: (row) => {
      const v = row.cells[i];
      return typeof v === "number" ? v : cellText(v);
    },
  }));
  const rows = result.rows.map((cells, i) => ({ key: String(i), cells }));
  return <DataTable aria-label={label} density="compact" columns={columns} rows={rows} rowKey={(r) => r.key} empty={<EmptyState kind="no-data" compact description="The dataset returned no rows." />} />;
}

/** The table view of a chart: x then one column per series. */
function ChartTable({ data, label }: { data: ChartData; label: string }) {
  const result: QueryResult = {
    columns: [{ name: "x", type: "VARCHAR" }, ...data.series.map((s) => ({ name: s.label, type: "DOUBLE" }))],
    rows: data.xs.map((x, i) => [formatX(x, data.xKind), ...data.series.map((s) => s.values[i] ?? null)]),
    row_count: data.xs.length,
    truncated: false,
  };
  return <ResultTable result={result} label={label} />;
}

function Kpi({ value, label }: { value: number | null; label: string }) {
  return (
    <div className="flex h-full flex-col justify-center">
      <span aria-label={`${label}: ${formatValue(value)}`} className="text-5xl font-semibold tracking-tight text-ink">
        {formatValue(value)}
      </span>
    </div>
  );
}

/** The widget's content for a result (no frame). */
export function WidgetContent({ widget, result, tableView }: { widget: Widget; result: QueryResult; tableView: boolean }) {
  const enc = widget.encodings ?? { agg: "none" as const };
  const label = widgetTitle(widget);
  switch (widget.type) {
    case "kpi":
      return <Kpi value={toKpi(result, enc)} label={label} />;
    case "table":
      return <ResultTable result={result} only={enc.columns ?? []} label={label} />;
    case "pie": {
      const slices = toSlices(result, enc);
      if (slices.length === 0) return <EmptyState kind="no-data" compact description="Nothing to plot: choose a category and a positive value column." />;
      return tableView ? (
        <ResultTable result={{ columns: [{ name: enc.x ?? "slice", type: "VARCHAR" }, { name: enc.y?.[0] ?? "value", type: "DOUBLE" }], rows: slices.map((s) => [s.label, s.value]), row_count: slices.length, truncated: false }} label={label} />
      ) : (
        <PieChart slices={slices} label={label} />
      );
    }
    case "line":
    case "area":
    case "bar": {
      const data = toChartData(result, enc);
      if (data.xs.length === 0 || data.series.length === 0) {
        return <EmptyState kind="no-data" compact description="Nothing to plot: choose an x column and at least one value column." />;
      }
      return tableView ? <ChartTable data={data} label={label} /> : <CartesianChart data={data} kind={widget.type} label={label} />;
    }
    default:
      return null;
  }
}

export type WidgetState = { result?: QueryResult; error?: unknown; loading: boolean; noWarehouse?: boolean };

/** A widget in its card: header with title and the table-view switch, then the content. */
export function WidgetCard({ widget, state, actions }: { widget: Widget; state: WidgetState; actions?: ReactNode }) {
  const [tableView, setTableView] = useState(false);
  const title = widgetTitle(widget);
  const chart = widget.type === "line" || widget.type === "area" || widget.type === "bar" || widget.type === "pie";
  let body: ReactNode;
  if (widget.type === "text") {
    body = <p className="text-body whitespace-pre-wrap text-foreground">{widget.text ?? ""}</p>;
  } else if (state.noWarehouse) {
    body = <EmptyState kind="no-data" compact description="This dashboard has no SQL warehouse yet; an editor picks one." />;
  } else if (state.error && !state.result) {
    const cue = datasetErrorCue(state.error);
    body = <EmptyState kind="no-permission" compact title={cue.title} description={cue.detail} />;
  } else if (!state.result) {
    body = <div aria-label={`Loading ${title}`} className="h-full animate-shimmer rounded-md bg-subtle" />;
  } else {
    body = (
      <div className={state.loading ? "h-full opacity-60 transition-opacity" : "h-full"}>
        <WidgetContent widget={widget} result={state.result} tableView={tableView} />
      </div>
    );
  }
  return (
    <section aria-label={title} className="flex h-full min-h-0 flex-col rounded-lg border border-border bg-surface p-3 shadow-xs">
      <header className="mb-2 flex min-h-6 items-center justify-between gap-2">
        {widget.type === "text" && !widget.title ? <span /> : <h3 className="truncate text-body font-semibold text-ink">{title}</h3>}
        <div className="flex shrink-0 items-center gap-1">
          {chart && state.result ? (
            <Button
              size="xs"
              variant="ghost"
              iconOnly
              icon={Table2}
              aria-label={tableView ? `Show ${title} as a chart` : `Show ${title} as a table`}
              aria-pressed={tableView}
              onClick={() => setTableView((v) => !v)}
            />
          ) : null}
          {actions}
        </div>
      </header>
      <div className="min-h-0 flex-1 overflow-auto">{body}</div>
      {state.result?.truncated ? <p className="mt-1 text-2xs text-muted">Showing the first {state.result.rows.length.toLocaleString("en-US")} rows.</p> : null}
    </section>
  );
}
