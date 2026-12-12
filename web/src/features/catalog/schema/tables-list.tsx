"use client";

import { useRouter } from "next/navigation";
import { Card, DataTable, EmptyState, Toolbar, type Column } from "@/components/kit";
import { LoadMore } from "@/components/kit/load-more";
import { formatTimestamp, includesText } from "@/lib/format";
import type { TableInfo } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import { useCatalogHref } from "../use-catalog-href";
import { useTablePages } from "../paging";
import { QueryFailure } from "../shared/query-state";

const columns: Column<TableInfo>[] = [
  {
    id: "name",
    header: "Name",
    cell: (row) => <span className="font-medium text-ink">{row.name}</span>,
    sortValue: (row) => row.name,
    flags: (row) => [row.table_type.toLowerCase(), row.data_source_format.toLowerCase(), ...(row.browse_only ? ["browse only"] : [])],
  },
  { id: "owner", header: "Owner", cell: (row) => row.owner, sortValue: (row) => row.owner, hideBelow: "sm" },
  { id: "comment", header: "Comment", flex: true, cell: (row) => row.comment ?? <span className="text-muted">-</span> },
  { id: "created", header: "Created", numeric: true, cell: (row) => formatTimestamp(row.created_at), sortValue: (row) => row.created_at ?? 0, hideBelow: "md" },
];

export function TablesList({ catalog, schema }: { catalog: string; schema: string }) {
  const tables = useTablePages(catalog, schema);
  const router = useRouter();
  const catalogHref = useCatalogHref();
  const { get, patch } = useUrlState();
  const filter = get("q") ?? "";
  const rows = tables.rows?.filter((t) => includesText(t.name, filter));

  if (tables.isError && !tables.rows) {
    return <QueryFailure error={tables.error} onRetry={() => void tables.refetch()} what="schema's tables" privilege="USE SCHEMA" />;
  }
  return (
    <>
      <Toolbar search={{ value: filter, onChange: (value) => patch({ q: value, page: null }), placeholder: "Filter tables" }} />
      <Card flush>
        <DataTable
          aria-label={`Tables in ${catalog}.${schema}`}
          columns={columns}
          rows={rows}
          rowKey={(row) => row.name}
          onRowClick={(row) => router.push(catalogHref(catalog, schema, row.name))}
          defaultSort={{ id: "name", desc: false }}
          empty={
            filter ? (
              <EmptyState
                kind="no-matches"
                description={tables.hasMore ? `No loaded table name contains "${filter}". Load more to search further.` : `No table name contains "${filter}".`}
              />
            ) : (
              <EmptyState
                kind="no-data"
                title="No tables you can read"
                description="Tables are created by jobs or by engines through the Iceberg REST catalog; you see those you hold SELECT on."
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
