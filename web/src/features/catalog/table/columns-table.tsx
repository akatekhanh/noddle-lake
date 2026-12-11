"use client";

import { Card, DataTable, EmptyState, type Column } from "@/components/kit";
import type { ColumnInfo } from "@/lib/api/types";

type Props = { columns: ColumnInfo[] | undefined; maskedColumns: string[] };

/** Dense column list: flags as chips under the name, the comment is the only flexible column. */
export function ColumnsTable({ columns, maskedColumns }: Props) {
  const definitions: Column<ColumnInfo>[] = [
    { id: "position", header: "#", numeric: true, cell: (row) => (row.position ?? 0) + 1, sortValue: (row) => row.position ?? 0 },
    {
      id: "name",
      header: "Name",
      cell: (row) => <span className="font-medium text-ink">{row.name}</span>,
      sortValue: (row) => row.name ?? "",
      flags: (row) => [...(row.nullable === false ? ["not null"] : []), ...(maskedColumns.includes(row.name ?? "") ? ["masked"] : [])],
    },
    { id: "type", header: "Type", cell: (row) => <span className="font-mono text-xs">{row.type_text ?? row.type_name}</span>, sortValue: (row) => row.type_text ?? "" },
    { id: "comment", header: "Comment", flex: true, cell: (row) => row.comment ?? <span className="text-muted">-</span>, hideBelow: "sm" },
  ];
  return (
    <Card flush>
      <DataTable
        aria-label="Columns"
        urlPrefix="c_"
        columns={definitions}
        rows={columns}
        rowKey={(row) => row.name ?? String(row.position)}
        defaultSort={{ id: "position", desc: false }}
        empty={<EmptyState kind="no-data" compact title="No columns" description="The table's current schema has no columns." />}
      />
    </Card>
  );
}
