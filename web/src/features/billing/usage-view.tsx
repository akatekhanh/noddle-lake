"use client";

import { useState } from "react";
import { Card, DataTable, EmptyState, Select, StatTile, Toolbar, type Column, type SelectOption } from "@/components/kit";
import { formatCount } from "@/lib/format";
import type { UsageGroup, UsageQuery, UsageRow, UsageSummary } from "@/lib/api/endpoints/platform-ops";
import { useUrlState } from "@/lib/url-state";

// The usage summary both consoles show (getPlatformUsage, getAccountUsage):
// quantities per meter, no prices - ADR-034 (billing stack) is open, so
// metering and system.billing.usage are all there is.

export const METER_LABEL: Record<string, string> = {
  compute: "Compute",
  sql_warehouse: "SQL warehouses",
  serving: "Serving",
  oltp: "OLTP databases",
  streaming_ingest: "Stream ingest",
  ai_tokens: "AI tokens",
  serving_endpoint: "Serving endpoints",
  vector_search: "Vector search",
  managed_storage: "Managed storage",
  egress: "Egress",
};

const DAYS: SelectOption[] = [
  { value: "7", label: "Last 7 days" },
  { value: "30", label: "Last 30 days" },
  { value: "90", label: "Last 90 days" },
];

const DAY_MS = 86_400_000;

export function formatQuantity(value: number, unit: string): string {
  if (unit === "bytes") {
    const units = ["B", "KB", "MB", "GB", "TB"];
    let v = value;
    let i = 0;
    while (v >= 1024 && i < units.length - 1) {
      v /= 1024;
      i++;
    }
    return `${v.toFixed(i === 0 ? 0 : 1)} ${units[i]}`;
  }
  const digits = value >= 100 ? 0 : value >= 1 ? 2 : 4;
  return `${new Intl.NumberFormat(undefined, { maximumFractionDigits: digits }).format(value)} ${unit}`;
}

/** The window and grouping from the URL (`days`, `by`); the meter is always a group. */
export function useUsageQuery(groups: SelectOption[], extra: Partial<UsageQuery> = {}): { query: UsageQuery; by: UsageGroup; days: string } {
  const { get } = useUrlState();
  const days = DAYS.some((d) => d.value === get("days")) ? get("days")! : "30";
  const by = (groups.find((g) => g.value === get("by"))?.value ?? groups[0]!.value) as UsageGroup;
  // Whole UTC days, fixed when the page opens, so the key is stable.
  const [end] = useState(() => Math.ceil(Date.now() / DAY_MS) * DAY_MS);
  const query: UsageQuery = { start_time: end - Number(days) * DAY_MS, end_time: end, group_by: [by], ...extra };
  return { query, by, days };
}

type Props = {
  title: string;
  description: string;
  groups: SelectOption[];
  by: UsageGroup;
  days: string;
  summary: UsageSummary | undefined;
  error: unknown;
  onRetry: () => void;
  /** Name for an account or workspace id, when known. */
  nameOf?: (kind: "account" | "workspace", id: string) => string;
};

function totals(rows: UsageRow[]): { meter: string; unit: string; quantity: number }[] {
  const byMeter = new Map<string, { meter: string; unit: string; quantity: number }>();
  for (const r of rows) {
    const t = byMeter.get(r.meter) ?? { meter: r.meter, unit: r.unit, quantity: 0 };
    t.quantity += r.quantity;
    byMeter.set(r.meter, t);
  }
  return [...byMeter.values()].sort((a, b) => a.meter.localeCompare(b.meter));
}

function groupColumn(by: UsageGroup, nameOf: Props["nameOf"]): Column<UsageRow> {
  const id = (v: string | null | undefined) => v ?? "-";
  switch (by) {
    case "day":
      return { id: "day", header: "Day (UTC)", cell: (r) => (r.day == null ? "-" : new Date(r.day).toISOString().slice(0, 10)), sortValue: (r) => r.day ?? 0 };
    case "account":
      return { id: "account", header: "Account", flex: true, cell: (r) => (r.account_id ? (nameOf?.("account", r.account_id) ?? r.account_id) : "-"), sortValue: (r) => id(r.account_id) };
    case "workspace":
      return {
        id: "workspace",
        header: "Workspace",
        flex: true,
        cell: (r) => (r.workspace_id ? (nameOf?.("workspace", r.workspace_id) ?? r.workspace_id) : "Account-level"),
        sortValue: (r) => id(r.workspace_id),
      };
    case "compute":
      return { id: "compute", header: "Compute", flex: true, cell: (r) => <span className="font-mono text-xs break-all">{id(r.compute_id)}</span>, sortValue: (r) => id(r.compute_id) };
    default:
      return { id: "product", header: "Product", cell: (r) => (r.product === "ai" ? "AI" : r.product === "lakehouse" ? "Lakehouse" : "-"), sortValue: (r) => id(r.product) };
  }
}

export function UsageView({ title, description, groups, by, days, summary, error, onRetry, nameOf }: Props) {
  const { patch } = useUrlState();
  const rows = summary?.rows;
  const columns: Column<UsageRow>[] = [
    groupColumn(by, nameOf),
    { id: "meter", header: "Meter", cell: (r) => METER_LABEL[r.meter] ?? r.meter, sortValue: (r) => r.meter },
    { id: "quantity", header: "Quantity", numeric: true, cell: (r) => formatQuantity(r.quantity, r.unit), sortValue: (r) => r.quantity },
    { id: "records", header: "Records", numeric: true, hideBelow: "sm", cell: (r) => formatCount(r.records), sortValue: (r) => r.records },
  ];
  return (
    <div className="flex flex-col gap-4">
      <Toolbar>
        <div className="flex flex-wrap gap-2">
          <div className="w-40">
            <Select aria-label="Window" value={days} onValueChange={(value) => patch({ days: value })} options={DAYS} />
          </div>
          <div className="w-40">
            <Select aria-label="Group by" value={by} onValueChange={(value) => patch({ by: value })} options={groups} />
          </div>
        </div>
      </Toolbar>
      <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4">
        {rows === undefined
          ? [0, 1, 2].map((i) => <StatTile key={i} label="Usage" value="" loading />)
          : totals(rows).map((t) => <StatTile key={t.meter} label={METER_LABEL[t.meter] ?? t.meter} value={formatQuantity(t.quantity, t.unit)} />)}
      </div>
      <Card flush title={title} description={description}>
        <DataTable
          aria-label={title}
          columns={columns}
          rows={rows}
          rowKey={(r) => `${r.day ?? ""}:${r.account_id ?? ""}:${r.workspace_id ?? ""}:${r.compute_id ?? ""}:${r.product ?? ""}:${r.meter}`}
          error={error}
          onRetry={onRetry}
          defaultSort={by === "day" ? { id: "day", desc: true } : { id: "quantity", desc: true }}
          empty={
            <EmptyState
              kind="no-data"
              title="No usage in this window"
              description="Usage is rolled up hourly from compute running time, stream ingest, AI gateway tokens, OLTP instances, serving endpoints, mart refreshes and vector search endpoints; managed storage is a daily snapshot."
            />
          }
        />
      </Card>
    </div>
  );
}
