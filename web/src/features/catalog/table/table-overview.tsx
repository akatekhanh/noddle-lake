"use client";

import { Card, Chip } from "@/components/kit";
import { KeyValueList, PrincipalChip, RelativeTime } from "@/components/patterns";
import { formatCount, formatTimestamp } from "@/lib/format";
import type { ColumnInfo, TableInfo, TablePolicies } from "@/lib/api/types";

/** Type families of a column list, most common first: [["BIGINT", 3], ["STRING", 2]]. */
export function typeFamilies(columns: ColumnInfo[]): [string, number][] {
  const counts = new Map<string, number>();
  for (const column of columns) {
    const family = (column.type_name ?? column.type_text ?? "unknown").toUpperCase().replace(/[<(].*$/, "");
    counts.set(family, (counts.get(family) ?? 0) + 1);
  }
  return [...counts].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
}

type Props = {
  table: TableInfo;
  fullName: string;
  policies: TablePolicies | undefined;
  system: boolean;
  /** The caller sees the table through BROWSE only (browse_only or no data privilege). */
  browseOnly?: boolean;
  /** The caller lacks MANAGE, so the policies are not readable to them. */
  policiesLocked?: boolean;
};

/** Overview tab of a table: about, schema summary, policies and properties, from getTable (and getTablePolicies). */
export function TableOverview({ table, fullName, policies, system, browseOnly = table.browse_only, policiesLocked = false }: Props) {
  const columns = table.columns ?? [];
  const notNull = columns.filter((c) => c.nullable === false).length;
  const commented = columns.filter((c) => c.comment).length;
  const properties = Object.entries(table.properties ?? {});
  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
      <div className="flex min-w-0 flex-col gap-4">
        <Card title="About">
          <KeyValueList
            items={[
              { label: "Full name", value: fullName, mono: true, copy: fullName },
              { label: "Type", value: `${table.table_type.toLowerCase()}, ${table.data_source_format.toLowerCase()}` },
              { label: "Owner", value: <PrincipalChip name={table.owner} /> },
              {
                label: "Created",
                value: (
                  <>
                    <RelativeTime ms={table.created_at} />
                    {table.created_by ? <span className="text-muted"> by {table.created_by}</span> : null}
                  </>
                ),
              },
              {
                label: "Updated",
                value: table.updated_at ? (
                  <>
                    <RelativeTime ms={table.updated_at} />
                    {table.updated_by ? <span className="text-muted"> by {table.updated_by}</span> : null}
                  </>
                ) : null,
              },
              { label: "Storage location", value: table.storage_location, mono: true, copy: table.storage_location, show: Boolean(table.storage_location) },
              { label: "Table id", value: table.table_id, mono: true, copy: table.table_id },
              { label: "Access", value: "Browse only: metadata visible, data not readable", show: Boolean(browseOnly) },
            ]}
          />
        </Card>
        <Card title="Properties" description={properties.length ? `${properties.length} set on the table` : undefined}>
          {properties.length === 0 ? (
            <p className="text-xs text-muted">No properties.</p>
          ) : (
            <KeyValueList items={properties.map(([key, value]) => ({ label: key, value, mono: true }))} />
          )}
        </Card>
      </div>
      <div className="flex min-w-0 flex-col gap-4">
        <Card title="Schema">
          <KeyValueList
            items={[
              { label: "Columns", value: formatCount(columns.length) },
              { label: "Not null", value: formatCount(notNull) },
              { label: "With comment", value: `${commented} of ${columns.length}` },
            ]}
          />
          {columns.length > 0 ? (
            <div className="mt-3 flex flex-wrap gap-1" aria-label="Column types">
              {typeFamilies(columns).map(([family, count]) => (
                <Chip key={family} tone="outline" mono>
                  {family} {count}
                </Chip>
              ))}
            </div>
          ) : null}
        </Card>
        {system ? null : policiesLocked ? (
          <Card title="Policies" description="Applied to every reader except the table owner and metastore admins.">
            <p className="text-xs text-muted">Only holders of MANAGE on this table can see its row filter and column masks; they still apply to your queries.</p>
          </Card>
        ) : (
          <Card title="Policies" description="Applied to every reader except the table owner and metastore admins.">
            <KeyValueList
              items={[
                { label: "Row filter", value: policies ? (policies.row_filter ? <span className="ident break-all">{policies.row_filter.expression}</span> : "None") : "-" },
                {
                  label: "Column masks",
                  value: policies ? (policies.column_masks.length ? policies.column_masks.map((m) => m.column).join(", ") : "None") : "-",
                },
              ]}
            />
          </Card>
        )}
        <p className="text-[11px] text-muted">Last changed {formatTimestamp(table.updated_at ?? table.created_at)}.</p>
      </div>
    </div>
  );
}
