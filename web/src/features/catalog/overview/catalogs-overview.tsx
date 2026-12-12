"use client";

import { Cable, Library, Plus } from "lucide-react";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, Card, DataTable, EmptyState, PageHeader, StatTile, Toolbar, type Column } from "@/components/kit";
import { LoadMore } from "@/components/kit/load-more";
import { formatCount, formatTimestamp, includesText } from "@/lib/format";
import type { CatalogInfo } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import { useCatalogHref } from "../use-catalog-href";
import { useCatalogPages } from "../paging";
import { CreateForeignCatalogDialog } from "../foreign/create-foreign-catalog-dialog";
import { CreateCatalogDialog } from "./create-catalog-dialog";
import { MetastoreHeader } from "./metastore-header";
import { useWorkspaceMetastore } from "./use-metastore";

const columns: Column<CatalogInfo>[] = [
  {
    id: "name",
    header: "Name",
    cell: (row) => <span className="font-medium text-ink">{row.name}</span>,
    sortValue: (row) => row.name,
    flags: (row) => [
      ...(row.catalog_type === "SYSTEM_CATALOG" ? ["System"] : []),
      ...(row.isolation_mode === "ISOLATED" ? ["isolated"] : []),
      ...(row.browse_only ? ["browse only"] : []),
    ],
  },
  { id: "owner", header: "Owner", cell: (row) => row.owner, sortValue: (row) => row.owner, hideBelow: "sm" },
  { id: "comment", header: "Comment", flex: true, cell: (row) => row.comment ?? <span className="text-muted">-</span> },
  {
    id: "created",
    header: "Created",
    numeric: true,
    cell: (row) => formatTimestamp(row.created_at),
    sortValue: (row) => row.created_at,
    hideBelow: "md",
  },
];

/** "12" when every row is loaded, "50+" while the server has more. */
function countLabel(count: number, more: boolean): string {
  return `${formatCount(count)}${more ? "+" : ""}`;
}

/**
 * /catalog: the catalogs the caller may browse, LIST_PAGE_SIZE at a time
 * (listCatalogs pages) with "Load more"; the stat tiles count the loaded
 * rows and say so while more exist, instead of listing every catalog first.
 */
export function CatalogsOverview() {
  const catalogs = useCatalogPages();
  const router = useRouter();
  const catalogHref = useCatalogHref();
  const { get, patch } = useUrlState();
  const [creating, setCreating] = useState(false);
  const [creatingForeign, setCreatingForeign] = useState(false);
  const metastore = useWorkspaceMetastore();
  // Disabled only once the effective permissions say no; the server checks regardless.
  const createRefusal =
    metastore.known && !metastore.canCreateCatalog
      ? `Ask a metastore admin${metastore.owner ? ` (${metastore.owner})` : ""} to grant CREATE CATALOG.`
      : null;
  const createButton = (variant: "primary" | "secondary") => (
    <Button variant={variant} icon={Plus} onClick={() => setCreating(true)} disabled={createRefusal !== null} title={createRefusal ?? undefined}>
      Create catalog
    </Button>
  );
  const filter = get("q") ?? "";
  const loaded = catalogs.rows;
  const rows = loaded?.filter((c) => includesText(c.name, filter) || includesText(c.comment ?? "", filter));
  const isolated = loaded?.filter((c) => c.isolation_mode === "ISOLATED").length ?? 0;
  const more = catalogs.hasMore;

  return (
    <div className="mx-auto max-w-[1200px]">
      <PageHeader
        title="Catalog"
        icon={Library}
        description="Catalogs you may browse. Open one to see its schemas, tables, grants and workspace bindings."
        actions={
          <div className="flex flex-col items-end gap-1">
            <div className="flex flex-wrap justify-end gap-2">
              <Button icon={Cable} onClick={() => setCreatingForeign(true)} disabled={createRefusal !== null} title={createRefusal ?? undefined}>
                Create foreign catalog
              </Button>
              {createButton("primary")}
            </div>
            {createRefusal ? <p className="max-w-xs text-right text-xs text-muted">{createRefusal}</p> : null}
          </div>
        }
      />
      <MetastoreHeader />
      <div className="mb-4 grid grid-cols-2 gap-3 sm:max-w-md">
        <StatTile
          label="Catalogs"
          value={countLabel(loaded?.length ?? 0, more)}
          loading={catalogs.isPending}
          hint={more ? "Loaded so far" : undefined}
        />
        <StatTile label="Isolated" value={countLabel(isolated, more)} loading={catalogs.isPending} hint="Bound to workspaces" />
      </div>
      <Toolbar search={{ value: filter, onChange: (value) => patch({ q: value, page: null }), placeholder: "Filter catalogs" }} />
      <Card flush>
        <DataTable
          aria-label="Catalogs"
          columns={columns}
          rows={rows}
          rowKey={(row) => row.name}
          error={catalogs.isFetchNextPageError ? undefined : catalogs.error}
          onRetry={() => void catalogs.refetch()}
          onRowClick={(row) => router.push(catalogHref(row.name))}
          defaultSort={{ id: "name", desc: false }}
          empty={
            filter ? (
              <EmptyState
                kind="no-matches"
                description={
                  more
                    ? `No loaded catalog name or comment contains "${filter}". Load more to search further.`
                    : `No catalog name or comment contains "${filter}".`
                }
              />
            ) : (
              <EmptyState
                kind="no-data"
                title="No catalogs yet"
                description={
                  createRefusal
                    ? "Ask an owner for BROWSE or USE CATALOG on theirs."
                    : "Create one, or ask an owner for BROWSE or USE CATALOG on theirs."
                }
                action={createRefusal ? undefined : createButton("secondary")}
              />
            )
          }
        />
        <LoadMore
          loaded={loaded?.length ?? 0}
          noun="catalogs"
          hasMore={more}
          loading={catalogs.isFetchingNextPage}
          onLoadMore={catalogs.loadMore}
          error={catalogs.isFetchNextPageError ? catalogs.error : undefined}
        />
      </Card>
      <CreateCatalogDialog open={creating} onOpenChange={setCreating} />
      <CreateForeignCatalogDialog open={creatingForeign} onOpenChange={setCreatingForeign} />
    </div>
  );
}
