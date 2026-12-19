"use client";

import { Cable, Plus } from "lucide-react";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Card, DataTable, EmptyState, PageHeader, Toolbar, type Column } from "@/components/kit";
import { LoadMore } from "@/components/kit/load-more";
import { BrowseOnlyName, CopyButton, FilterTiles, GatedButton, NameCell, ObjectIcon, PrincipalChip, RelativeTime, useListShortcuts } from "@/components/patterns";
import { formatCount, includesText } from "@/lib/format";
import type { CatalogInfo } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import { useCatalogHref } from "../use-catalog-href";
import { useCatalogPages } from "../paging";
import { ObjectTitle } from "../shared/object-title";
import { catalogNodeKind, type CatalogKind } from "../tree/tree-node";
import { CreateForeignCatalogDialog } from "../foreign/create-foreign-catalog-dialog";
import { CreateCatalogDialog } from "./create-catalog-dialog";
import { MetastoreHeader } from "./metastore-header";
import { useWorkspaceMetastore } from "./use-metastore";

const TYPE_LABEL: Record<CatalogKind, string> = {
  catalog: "managed",
  database: "database instance",
  foreign_catalog: "foreign",
  system_catalog: "system",
};

const typeOf = (row: CatalogInfo) => TYPE_LABEL[catalogNodeKind(row)];

const columns: Column<CatalogInfo>[] = [
  {
    id: "name",
    header: "Name",
    cell: (row) => (
      <NameCell
        icon={<ObjectIcon kind={catalogNodeKind(row)} size="md" tile browseOnly={row.browse_only} />}
        name={<BrowseOnlyName name={row.name} browseOnly={row.browse_only} />}
        secondary={
          <>
            <span>{typeOf(row)}</span>
            {row.connection_name ? <span>via {row.connection_name}</span> : null}
          </>
        }
      />
    ),
    sortValue: (row) => row.name,
    flags: (row) => [
      ...(row.catalog_type === "SYSTEM_CATALOG" ? ["System"] : []),
      ...(row.isolation_mode === "ISOLATED" ? ["isolated"] : []),
    ],
  },
  { id: "owner", header: "Owner", cell: (row) => <PrincipalChip name={row.owner} />, sortValue: (row) => row.owner, hideBelow: "sm" },
  { id: "comment", header: "Comment", flex: true, cell: (row) => row.comment ?? <span className="text-muted">-</span> },
  {
    id: "updated",
    header: "Updated",
    cell: (row) => <RelativeTime ms={row.updated_at ?? row.created_at} />,
    sortValue: (row) => row.updated_at ?? row.created_at,
    hideBelow: "md",
  },
];

const VIEWS = ["managed", "databases", "foreign", "system", "isolated"] as const;
type View = (typeof VIEWS)[number];

function inView(row: CatalogInfo, view: View): boolean {
  if (view === "isolated") return row.isolation_mode === "ISOLATED";
  if (view === "databases") return catalogNodeKind(row) === "database";
  return typeOf(row) === view;
}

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
  // Disabled while the effective permissions load ("Checking your access..."), then only
  // when they say no; a failed check leaves it enabled - the server checks regardless.
  const checking = metastore.checking;
  const createRefusal =
    metastore.known && !metastore.canCreateCatalog
      ? `Ask a metastore admin${metastore.owner ? ` (${metastore.owner})` : ""} to grant CREATE CATALOG.`
      : null;
  const createButton = (variant: "primary" | "secondary") => (
    <GatedButton
      allowed={createRefusal === null}
      checking={checking}
      reason={`Needs CREATE CATALOG on the metastore. ${createRefusal ?? ""}`}
      variant={variant}
      icon={Plus}
      onClick={() => setCreating(true)}
    >
      Create catalog
    </GatedButton>
  );
  useListShortcuts({ onNew: createRefusal === null && !checking ? () => setCreating(true) : null });
  const filter = get("q") ?? "";
  const view = VIEWS.find((v) => v === get("view")) ?? null;
  const loaded = catalogs.rows;
  const rows = loaded?.filter((c) => (includesText(c.name, filter) || includesText(c.comment ?? "", filter)) && (!view || inView(c, view)));
  const more = catalogs.hasMore;
  const tile = (v: View, label: string, hint: string) => {
    const count = loaded?.filter((c) => inView(c, v)).length;
    return { value: v, label, count, display: count === undefined ? undefined : countLabel(count, more), hint };
  };

  return (
    <div className="mx-auto max-w-[1200px]">
      <PageHeader
        title={<ObjectTitle kind="catalog" name="Catalog" />}
        description="Catalogs you may browse. Open one to see its schemas, tables, grants and workspace bindings."
        actions={
          <div className="flex flex-col items-end gap-1">
            <div className="flex flex-wrap justify-end gap-2">
              <GatedButton
                allowed={createRefusal === null}
                checking={checking}
                reason={`Needs CREATE CATALOG on the metastore. ${createRefusal ?? ""}`}
                icon={Cable}
                onClick={() => setCreatingForeign(true)}
              >
                Create foreign catalog
              </GatedButton>
              {createButton("primary")}
            </div>
            {createRefusal ? <p className="max-w-xs text-right text-xs text-muted">{createRefusal}</p> : null}
          </div>
        }
      />
      <MetastoreHeader />
      <FilterTiles<View>
        aria-label="Catalogs by type"
        value={view}
        onChange={(next) => patch({ view: next, page: null })}
        tiles={[
          { value: null, label: "Catalogs", count: catalogs.isPending ? undefined : (loaded?.length ?? 0), display: countLabel(loaded?.length ?? 0, more), hint: more ? "Loaded so far" : undefined },
          tile("managed", "Managed", "Lake storage"),
          tile("databases", "Databases", "Database instances"),
          tile("foreign", "Foreign", "Through a connection"),
          tile("system", "System", "Read-only"),
          tile("isolated", "Isolated", "Bound to workspaces"),
          // Kinds the caller has none of stay out of the row (unless active), so it fits one line.
        ].filter((t) => t.value === null || t.value === view || t.count !== 0)}
      />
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
          rowActions={(row) => <CopyButton value={row.name} label={`Copy catalog name ${row.name}`} />}
          defaultSort={{ id: "name", desc: false }}
          empty={
            filter || view ? (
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
