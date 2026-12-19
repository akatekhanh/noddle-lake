"use client";

import { useRouter } from "next/navigation";
import { Card, DataTable, EmptyState, Toolbar, type Column } from "@/components/kit";
import { LoadMore } from "@/components/kit/load-more";
import { BrowseOnlyName, CopyButton, FilterChips, NameCell, ObjectIcon, PrincipalChip, RelativeTime, useListShortcuts } from "@/components/patterns";
import { countBy, includesText } from "@/lib/format";
import type { TableInfo } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import { useCatalogHref } from "../use-catalog-href";
import { useTablePages } from "../paging";
import { tableKind } from "../tree/tree-node";
import { QueryFailure } from "../shared/query-state";

const columns: Column<TableInfo>[] = [
  {
    id: "name",
    header: "Name",
    cell: (row) => (
      <NameCell
        icon={<ObjectIcon kind={tableKind(row.table_type)} size="md" tile browseOnly={row.browse_only} />}
        name={<BrowseOnlyName name={row.name} browseOnly={row.browse_only} />}
        secondary={<span className="whitespace-nowrap">{`${row.table_type.toLowerCase().replace("_", " ")} · ${row.data_source_format.toLowerCase()}`}</span>}
      />
    ),
    sortValue: (row) => row.name,
  },
  { id: "columns", header: "Columns", numeric: true, cell: (row) => row.columns?.length ?? "-", sortValue: (row) => row.columns?.length ?? 0, hideBelow: "sm" },
  { id: "owner", header: "Owner", cell: (row) => <PrincipalChip name={row.owner} />, sortValue: (row) => row.owner, hideBelow: "sm" },
  { id: "comment", header: "Comment", flex: true, cell: (row) => row.comment ?? <span className="text-muted">-</span> },
  {
    id: "updated",
    header: "Updated",
    cell: (row) => <RelativeTime ms={row.updated_at ?? row.created_at} />,
    sortValue: (row) => row.updated_at ?? row.created_at ?? 0,
    hideBelow: "md",
  },
];

export function TablesList({ catalog, schema }: { catalog: string; schema: string }) {
  const tables = useTablePages(catalog, schema);
  const router = useRouter();
  const catalogHref = useCatalogHref();
  const { get, patch } = useUrlState();
  useListShortcuts();
  const filter = get("q") ?? "";
  const type = get("type");
  const types = tables.rows ? countBy(tables.rows, (t) => t.table_type) : {};
  const rows = tables.rows?.filter((t) => (includesText(t.name, filter) || includesText(t.comment ?? "", filter)) && (!type || t.table_type === type));

  if (tables.isError && !tables.rows) {
    return <QueryFailure error={tables.error} onRetry={() => void tables.refetch()} what="schema's tables" privilege="USE SCHEMA" securable={`${catalog}.${schema}`} type="schema" />;
  }
  return (
    <>
      <Toolbar search={{ value: filter, onChange: (value) => patch({ q: value, page: null }), placeholder: "Filter tables by name or comment" }}>
        {Object.keys(types).length > 1 || type ? (
          <FilterChips<string>
            aria-label="Table type"
            value={type}
            onChange={(next) => patch({ type: next, page: null })}
            options={Object.entries(types).map(([value, count]) => ({ value, label: value.toLowerCase(), count }))}
          />
        ) : null}
      </Toolbar>
      <Card flush>
        <DataTable
          aria-label={`Tables in ${catalog}.${schema}`}
          columns={columns}
          rows={rows}
          rowKey={(row) => row.name}
          onRowClick={(row) => router.push(catalogHref(catalog, schema, row.name))}
          rowActions={(row) => <CopyButton value={`${catalog}.${schema}.${row.name}`} label={`Copy full name of ${row.name}`} />}
          defaultSort={{ id: "name", desc: false }}
          empty={
            filter || type ? (
              <EmptyState
                kind="no-matches"
                description={tables.hasMore ? `No loaded table matches "${filter}". Load more to search further.` : `No table matches the filter.`}
              />
            ) : (
              <EmptyState
                kind="no-data"
                title="No tables you can see"
                description="Tables are created by jobs or by engines through the Iceberg REST catalog; you see those you may browse, and read those you hold SELECT on."
              />
            )
          }
        />
        <LoadMore
          loaded={tables.rows?.length ?? 0}
          noun="tables"
          hasMore={tables.hasMore}
          loading={tables.isFetchingNextPage}
          onLoadMore={tables.loadMore}
          error={tables.isFetchNextPageError ? tables.error : undefined}
        />
      </Card>
    </>
  );
}
