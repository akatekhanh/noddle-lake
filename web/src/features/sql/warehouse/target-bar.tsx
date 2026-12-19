"use client";

import { Combobox, Select, StatusPill } from "@/components/kit";
import { useCatalogPages } from "@/features/catalog/paging";
import type { Compute, ComputeState } from "@/lib/api/endpoints/compute";
import { usePickerSchemas } from "../queries";
import { MARTS_TARGET, type QueryTab } from "../tabs/query-tabs-store";

// The context of a query tab: where it runs (a SQL warehouse the caller can
// use, or the serving engine's marts) and the default catalog and schema
// that unqualified names resolve against.

const NONE = "__none__";

export const WAREHOUSE_STATE: Record<ComputeState, { status: string; label: string }> = {
  running: { status: "ready", label: "Running" },
  starting: { status: "provisioning", label: "Starting" },
  stopping: { status: "provisioning", label: "Stopping" },
  stopped: { status: "cancelled", label: "Stopped" },
  error: { status: "failed", label: "Error" },
};

/** The target a tab runs on: its own choice if still valid, else a running warehouse, else any, else marts. */
export function resolveTarget(tab: QueryTab, warehouses: Compute[] | undefined): string {
  if (tab.target === MARTS_TARGET) return MARTS_TARGET;
  if (tab.target && warehouses?.some((w) => w.id === tab.target)) return tab.target;
  if (!warehouses || warehouses.length === 0) return MARTS_TARGET;
  return (warehouses.find((w) => w.state === "running") ?? warehouses[0]!).id;
}

/** One line on the selected warehouse's state; empty when nothing needs saying. */
export function warehouseHint(warehouse: Compute | undefined): string | null {
  if (!warehouse) return null;
  switch (warehouse.state) {
    case "stopped":
      return "Stopped. Your first statement starts it; the statement waits until it is running.";
    case "starting":
      return "Starting. Statements wait until it is running.";
    case "stopping":
      return "Stopping. A new statement starts it again once it has stopped.";
    case "error":
      return warehouse.state_message ? `Error: ${warehouse.state_message}` : "The warehouse reported an error; statements may fail until it restarts.";
    default:
      return null;
  }
}

type Props = {
  tab: QueryTab;
  target: string;
  warehouses: Compute[] | undefined;
  onChange: (patch: Partial<QueryTab>) => void;
};

export function TargetBar({ tab, target, warehouses, onChange }: Props) {
  // Loaded catalog pages (shared with the side panel, whose "Load more" adds to them), plus the tab's own.
  // listCatalogs has no name filter (openapi listCatalogs), so the picker searches the loaded pages
  // and loads further ones on demand: scrolling to the end, "Load more", or a search with few matches.
  const catalogs = useCatalogPages();
  const catalogNames = [...new Set([...(catalogs.rows ?? []).map((c) => c.name), ...(tab.catalog ? [tab.catalog] : [])])];
  const schemas = usePickerSchemas(tab.catalog);
  const marts = target === MARTS_TARGET;
  const warehouse = warehouses?.find((w) => w.id === target);
  const hint = warehouseHint(warehouse);
  const targetOptions = [
    ...(warehouses ?? []).map((w) => ({ value: w.id, label: `${w.name} - ${WAREHOUSE_STATE[w.state].label.toLowerCase()}` })),
    { value: MARTS_TARGET, label: "Marts (serving engine)" },
  ];

  return (
    <div className="flex flex-col gap-1.5">
      <div className="grid gap-2 sm:grid-cols-[minmax(0,1.4fr)_minmax(0,1fr)_minmax(0,1fr)]">
        <Select
          aria-label="Warehouse"
          size="sm"
          value={target}
          onValueChange={(value) => onChange({ target: value })}
          placeholder={warehouses ? "Pick a warehouse" : "Loading warehouses..."}
          options={targetOptions}
        />
        <Combobox
          aria-label="Catalog"
          size="sm"
          noun="catalogs"
          value={tab.catalog || NONE}
          disabled={marts}
          onValueChange={(value) => onChange({ catalog: value === NONE ? "" : value, schema: "" })}
          options={[{ value: NONE, label: "No default catalog" }, ...catalogNames.map((name) => ({ value: name, label: name }))]}
          hasMore={catalogs.hasMore}
          loadingMore={catalogs.isFetchingNextPage}
          onLoadMore={catalogs.loadMore}
        />
        <Combobox
          aria-label="Schema"
          size="sm"
          noun="schemas"
          value={tab.schema || NONE}
          disabled={marts || tab.catalog === ""}
          onValueChange={(value) => onChange({ schema: value === NONE ? "" : value })}
          options={[{ value: NONE, label: "No default schema" }, ...(schemas.data ?? []).map((s) => ({ value: s.name, label: s.name }))]}
        />
      </div>
      <div className="flex flex-wrap items-center gap-2 text-xs text-muted">
        {warehouse ? <StatusPill status={WAREHOUSE_STATE[warehouse.state].status} label={WAREHOUSE_STATE[warehouse.state].label} /> : null}
        <span>
          {marts
            ? warehouses && warehouses.length === 0
              ? "No SQL warehouse you can use; queries run over this workspace's marts."
              : "Queries run over this workspace's marts in the serving engine."
            : (hint ?? `Statements run on ${warehouse?.name ?? "the warehouse"} as you, read-only.`)}
        </span>
      </div>
    </div>
  );
}
