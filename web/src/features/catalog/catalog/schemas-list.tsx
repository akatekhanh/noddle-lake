"use client";

import { Plus } from "lucide-react";
import { useRouter } from "next/navigation";
import { Button, Card, DataTable, EmptyState, Toolbar, type Column } from "@/components/kit";
import { LoadMore } from "@/components/kit/load-more";
import { BrowseOnlyName, CopyButton, NameCell, ObjectIcon, PrincipalChip } from "@/components/patterns";
import { formatTimestamp, includesText } from "@/lib/format";
import type { SchemaInfo } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import { useCatalogHref } from "../use-catalog-href";
import { useSchemaPages } from "../paging";
import { QueryFailure } from "../shared/query-state";

const columns: Column<SchemaInfo>[] = [
  {
    id: "name",
    header: "Name",
    cell: (row) => <NameCell icon={<ObjectIcon kind="schema" size="md" tile browseOnly={row.browse_only} />} name={<BrowseOnlyName name={row.name} browseOnly={row.browse_only} />} />,
    sortValue: (row) => row.name,
  },
  { id: "owner", header: "Owner", cell: (row) => <PrincipalChip name={row.owner} />, sortValue: (row) => row.owner, hideBelow: "sm" },
  { id: "comment", header: "Comment", flex: true, cell: (row) => row.comment ?? <span className="text-muted">-</span> },
  { id: "created", header: "Created", numeric: true, cell: (row) => formatTimestamp(row.created_at), sortValue: (row) => row.created_at, hideBelow: "md" },
];

type Props = { catalog: string; canCreate: boolean; onCreate: () => void };

export function SchemasList({ catalog, canCreate, onCreate }: Props) {
  const schemas = useSchemaPages(catalog);
  const router = useRouter();
  const catalogHref = useCatalogHref();
  const { get, patch } = useUrlState();
  const filter = get("q") ?? "";
  const rows = schemas.rows?.filter((s) => includesText(s.name, filter));

  if (schemas.isError && !schemas.rows) {
    return <QueryFailure error={schemas.error} onRetry={() => void schemas.refetch()} what="catalog's schemas" privilege="USE CATALOG" securable={catalog} type="catalog" />;
  }
  return (
    <>
      <Toolbar search={{ value: filter, onChange: (value) => patch({ q: value, page: null }), placeholder: "Filter schemas" }} />
      <Card flush>
        <DataTable
          aria-label={`Schemas in ${catalog}`}
          columns={columns}
          rows={rows}
          rowKey={(row) => row.name}
          onRowClick={(row) => router.push(catalogHref(catalog, row.name))}
          rowActions={(row) => <CopyButton value={`${catalog}.${row.name}`} label={`Copy full name of ${row.name}`} />}
          defaultSort={{ id: "name", desc: false }}
          empty={
            filter ? (
              <EmptyState
                kind="no-matches"
                description={schemas.hasMore ? `No loaded schema name contains "${filter}". Load more to search further.` : `No schema name contains "${filter}".`}
              />
            ) : (
              <EmptyState
                kind="no-data"
                title="No schemas you can use"
                description={canCreate ? "Create the first schema of this catalog." : "Schemas appear here once you hold USE SCHEMA on them."}
                action={
                  canCreate ? (
                    <Button icon={Plus} onClick={onCreate}>
                      Create schema
                    </Button>
                  ) : null
                }
              />
            )
          }
        />
        <LoadMore
          loaded={schemas.rows?.length ?? 0}
          noun="schemas"
          hasMore={schemas.hasMore}
          loading={schemas.isFetchingNextPage}
          onLoadMore={schemas.loadMore}
          error={schemas.isFetchNextPageError ? schemas.error : undefined}
        />
      </Card>
    </>
  );
}
