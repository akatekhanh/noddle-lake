"use client";

import { KeyRound } from "lucide-react";
import { Card, Chip, DataTable, EmptyState, StatusPill, type Column } from "@/components/kit";
import { formatCount, formatRelative, formatTimestamp } from "@/lib/format";
import type { SystemTable } from "@/lib/api/types";

type Props = { tables: SystemTable[] | undefined; error: unknown; onRetry: () => void; now: number };

function ColumnChips({ table }: { table: SystemTable }) {
  const keys = new Set(table.key_columns);
  return (
    <ul aria-label={`Columns of ${table.full_name}`} className="flex flex-wrap gap-1">
      {table.columns.map((column) => {
        const key = keys.has(column.name);
        return (
          <li key={column.name}>
            <Chip tone={key ? "accent" : "outline"} mono>
              {key ? <KeyRound role="img" aria-label="key" className="size-3 text-ink" /> : null}
              {column.name}
              <span className="text-muted">{column.type}</span>
            </Chip>
          </li>
        );
      })}
    </ul>
  );
}

function columns(now: number): Column<SystemTable>[] {
  return [
    {
      id: "table",
      header: "Table",
      sortValue: (table) => table.full_name,
      cell: (table) => <span className="font-mono text-xs font-medium text-ink">{table.full_name}</span>,
    },
    { id: "columns", header: "Columns", flex: true, cell: (table) => <ColumnChips table={table} /> },
    {
      id: "pending",
      header: "Pending rows",
      numeric: true,
      sortValue: (table) => table.pending_rows,
      cell: (table) => formatCount(table.pending_rows),
    },
    {
      id: "exported",
      header: "Last exported",
      hideBelow: "sm",
      sortValue: (table) => table.last_exported_at ?? 0,
      cell: (table) => (
        <span title={table.last_exported_at ? formatTimestamp(table.last_exported_at) : undefined}>{formatRelative(table.last_exported_at, now)}</span>
      ),
    },
    {
      id: "job",
      header: "Last export",
      hideBelow: "md",
      cell: (table) =>
        table.last_job?.status ? <StatusPill status={table.last_job.status} /> : <span className="text-xs text-muted">No export yet</span>,
    },
  ];
}

/** Every system table with its columns (key marked) and export state. */
export function SystemTablesTable({ tables, error, onRetry, now }: Props) {
  return (
    <Card title="Tables" description="Columns are fixed when a table is first created; the key decides which rows an export merges." flush>
      <DataTable
        aria-label="System tables"
        columns={columns(now)}
        rows={tables}
        rowKey={(table) => table.full_name}
        error={error}
        onRetry={onRetry}
        defaultSort={{ id: "table", desc: false }}
        empty={<EmptyState kind="no-data" compact title="No system tables" description="This metastore publishes no system tables." />}
      />
    </Card>
  );
}
