"use client";

import type { CSSProperties, ReactNode } from "react";
import { WidgetCard } from "../charts/widget-view";
import type { Definition, Page, Widget } from "../api";
import { GAP_PX, gridArea, ROW_PX, rowsNeeded } from "../grid";
import { useDatasetResult } from "../run-dataset";
import { datasetRequest, type FilterValues } from "../statement";

// A page of widgets on the 12-column grid. From md up every widget sits in
// its cell; below md they stack in order, each at its own height. Each
// widget asks for its dataset's rows; widgets of one dataset share one
// query (react-query dedupes on the request key).

export type GridSource = {
  dashboardId: string;
  version: "published" | "draft";
  definition: Definition;
  values: FilterValues;
};

/** The rows one widget shows, under the current filter values. */
export function useWidgetState(source: GridSource, widget: Widget) {
  const dataset = source.definition.datasets.find((d) => d.name === widget.dataset);
  const request = dataset && widget.type !== "text" ? datasetRequest(source.definition, dataset, source.values) : null;
  const q = useDatasetResult({
    dashboardId: source.dashboardId,
    version: source.version,
    dataset: widget.dataset ?? "",
    warehouseId: source.definition.warehouse_id,
    request,
  });
  return {
    result: q.data,
    error: q.error ?? (widget.type !== "text" && !dataset ? new Error(`Dataset ${widget.dataset ?? ""} is missing.`) : undefined),
    loading: q.isFetching,
    noWarehouse: widget.type !== "text" && !source.definition.warehouse_id,
  };
}

function Cell({ source, widget, actions }: { source: GridSource; widget: Widget; actions?: (w: Widget) => ReactNode }) {
  const state = useWidgetState(source, widget);
  return <WidgetCard widget={widget} state={state} actions={actions?.(widget)} />;
}

/** CSS of a widget's cell (desktop placement and mobile height as variables). */
export function cellStyle(widget: Widget): CSSProperties {
  return { "--area": gridArea(widget.position), "--h": `${widget.position.h * ROW_PX + (widget.position.h - 1) * GAP_PX}px` } as CSSProperties;
}

export const GRID_CLASS = "flex flex-col gap-3 md:grid md:grid-cols-12";
export const CELL_CLASS = "h-[var(--h)] min-h-0 md:h-auto md:[grid-area:var(--area)]";

export function gridStyle(widgets: Widget[]): CSSProperties {
  return { gridTemplateRows: `repeat(${rowsNeeded(widgets)}, ${ROW_PX}px)`, gap: GAP_PX };
}

export function DashboardGrid({ source, page }: { source: GridSource; page: Page }) {
  return (
    <div className={GRID_CLASS} style={gridStyle(page.widgets)} data-testid="dashboard-grid">
      {page.widgets.map((w) => (
        <div key={w.id} className={CELL_CLASS} style={cellStyle(w)}>
          <Cell source={source} widget={w} />
        </div>
      ))}
    </div>
  );
}
