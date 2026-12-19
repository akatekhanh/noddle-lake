"use client";

import { Card, DataTable, EmptyState, Toolbar, type Column } from "@/components/kit";
import { CopyButton, ListEmpty } from "@/components/patterns";
import { includesText } from "@/lib/format";
import type { ColumnInfo } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";

type Props = { columns: ColumnInfo[] | undefined; maskedColumns: string[] };

/**
 * Dense column list: flags as chips under the name, the comment is the only
 * flexible column; a filter (?cq=) over name, type and comment, copy-name
 * on hover.
 */
export function ColumnsTable({ columns, maskedColumns }: Props) {
  const { get, patch } = useUrlState();
  const filter = get("cq") ?? "";
  const rows = columns?.filter(
    (c) => filter === "" || includesText(c.name ?? "", filter) || includesText(c.type_text ?? c.type_name ?? "", filter) || includesText(c.comment ?? "", filter),
  );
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
    <>
      {columns && columns.length > 8 ? (
        <Toolbar search={{ value: filter, onChange: (value) => patch({ cq: value, c_page: null }), placeholder: "Filter columns by name, type or comment" }} />
      ) : null}
      <Card flush>
        <DataTable
          aria-label="Columns"
          urlPrefix="c_"
          density="compact"
          columns={definitions}
          rows={rows}
          rowKey={(row) => row.name ?? String(row.position)}
          rowActions={(row) => (row.name ? <CopyButton value={row.name} label={`Copy column name ${row.name}`} /> : null)}
          defaultSort={{ id: "position", desc: false }}
          empty={
            filter ? (
              <ListEmpty filtered noun="columns" onClear={() => patch({ cq: null })} />
            ) : (
              <EmptyState kind="no-data" compact title="No columns" description="The table's current schema has no columns." />
            )
          }
        />
      </Card>
    </>
  );
}
