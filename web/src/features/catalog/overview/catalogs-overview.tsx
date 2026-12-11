"use client";

import { Library, Plus } from "lucide-react";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, Card, DataTable, EmptyState, PageHeader, StatTile, Toolbar, type Column } from "@/components/kit";
import { formatCount, formatTimestamp, includesText } from "@/lib/format";
import type { CatalogInfo } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import { useCatalogHref } from "../use-catalog-href";
import { useCatalogs } from "../queries";
import { CreateCatalogDialog } from "./create-catalog-dialog";

const columns: Column<CatalogInfo>[] = [
  {
    id: "name",
    header: "Name",
    cell: (row) => <span className="font-medium text-ink">{row.name}</span>,
    sortValue: (row) => row.name,
    flags: (row) => [...(row.isolation_mode === "ISOLATED" ? ["isolated"] : []), ...(row.browse_only ? ["browse only"] : [])],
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

/** /catalog: every catalog the caller may browse. */
export function CatalogsOverview() {
  const catalogs = useCatalogs();
  const router = useRouter();
  const catalogHref = useCatalogHref();
  const { get, patch } = useUrlState();
  const [creating, setCreating] = useState(false);
  const filter = get("q") ?? "";
  const rows = catalogs.data?.filter((c) => includesText(c.name, filter) || includesText(c.comment ?? "", filter));
  const isolated = catalogs.data?.filter((c) => c.isolation_mode === "ISOLATED").length ?? 0;

  return (
    <div className="mx-auto max-w-[1200px]">
      <PageHeader
        title="Catalog"
        icon={Library}
        description="Catalogs you may browse. Open one to see its schemas, tables, grants and workspace bindings."
        actions={
          <Button variant="primary" icon={Plus} onClick={() => setCreating(true)}>
            Create catalog
          </Button>
        }
      />
      <div className="mb-4 grid grid-cols-2 gap-3 sm:max-w-md">
        <StatTile label="Catalogs" value={formatCount(catalogs.data?.length ?? 0)} loading={catalogs.isPending} />
        <StatTile label="Isolated" value={formatCount(isolated)} loading={catalogs.isPending} hint="Bound to workspaces" />
      </div>
      <Toolbar search={{ value: filter, onChange: (value) => patch({ q: value, page: null }), placeholder: "Filter catalogs" }} />
      <Card flush>
        <DataTable
          aria-label="Catalogs"
          columns={columns}
          rows={rows}
          rowKey={(row) => row.name}
          error={catalogs.error}
          onRetry={() => void catalogs.refetch()}
          onRowClick={(row) => router.push(catalogHref(row.name))}
          defaultSort={{ id: "name", desc: false }}
          empty={
            filter ? (
              <EmptyState kind="no-matches" description={`No catalog name or comment contains "${filter}".`} />
            ) : (
              <EmptyState
                kind="no-data"
                title="No catalogs yet"
                description="Create one, or ask an owner for BROWSE or USE CATALOG on theirs."
                action={
                  <Button icon={Plus} onClick={() => setCreating(true)}>
                    Create catalog
                  </Button>
                }
              />
            )
          }
        />
      </Card>
      <CreateCatalogDialog open={creating} onOpenChange={setCreating} />
    </div>
  );
}
