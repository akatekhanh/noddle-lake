"use client";

import { Play, Plus, Store } from "lucide-react";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, Card, DataTable, EmptyState, PageBody, PageHeader, Toolbar, type Column } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { NameCell, RelativeTime, useListShortcuts } from "@/components/patterns";
import { includesText } from "@/lib/format";
import type { Mart } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import { CreateMartDialog } from "./create-mart-dialog";
import { CopyState, RefreshMartButton, ServedSnapshot } from "./mart-copy";
import { MartSlideOver } from "./mart-slide-over";
import { martQueryHref, useMarts } from "./queries";

/**
 * /w/<workspace>/marts: serving copies of lake tables. A mart is not a
 * catalog object - it is governed through its source table - so it has its
 * own area next to Databases rather than a place in the catalog tree.
 */
export function MartsPage() {
  const marts = useMarts();
  const router = useRouter();
  const { root } = useWorkspaceRoute();
  const { get, patch } = useUrlState();
  const [creating, setCreating] = useState(false);
  useListShortcuts({ onNew: () => setCreating(true) });
  const filter = get("q") ?? "";
  const rows = marts.data?.filter((m) => includesText(m.name, filter) || includesText(m.source_table, filter));
  const selected = marts.data?.find((m) => m.name === get("drawer")) ?? null;
  const query = (mart: Mart) => router.push(martQueryHref(root, mart));

  const columns: Column<Mart>[] = [
    {
      id: "name",
      header: "Name",
      flex: true,
      cell: (row) => <NameCell name={row.name} secondary={<span className="font-mono break-all">from {row.source_table}</span>} />,
      sortValue: (row) => row.name,
    },
    { id: "snapshot", header: "Served snapshot", cell: (row) => <ServedSnapshot mart={row} />, hideBelow: "md" },
    { id: "copy", header: "Last copy", cell: (row) => <CopyState mart={row} /> },
    {
      id: "refreshed",
      header: "Refreshed",
      cell: (row) => <RelativeTime ms={row.refreshed_at ?? row.created_at} />,
      sortValue: (row) => row.refreshed_at ?? row.created_at,
      hideBelow: "md",
    },
  ];
  const actions = (row: Mart) => (
    <>
      <Button size="sm" variant="ghost" iconOnly icon={Play} aria-label={`Query ${row.name} in SQL editor`} title="Query in SQL editor" onClick={() => query(row)} />
      <RefreshMartButton mart={row} iconOnly />
    </>
  );

  return (
    <PageBody>
      <PageHeader
        title="Marts"
        icon={Store}
        description="Serving copies of lake tables, pinned to a snapshot, for dashboards and fast SQL. The lake stays the source of truth; access follows the source table's grants."
        actions={
          <Button variant="primary" icon={Plus} onClick={() => setCreating(true)} aria-keyshortcuts="n">
            Create mart
          </Button>
        }
      />
      <Toolbar search={{ value: filter, onChange: (value) => patch({ q: value, page: null }), placeholder: "Filter marts" }} />
      <Card flush>
        <DataTable
          aria-label="Marts"
          columns={columns}
          rows={rows}
          rowKey={(row) => row.id}
          error={marts.error}
          onRetry={() => void marts.refetch()}
          onRowClick={(row) => patch({ drawer: row.name }, "push")}
          activeKey={selected?.id ?? null}
          rowActions={actions}
          defaultSort={{ id: "name", desc: false }}
          empty={
            filter ? (
              <EmptyState kind="no-matches" description={`No mart name or source table contains "${filter}".`} />
            ) : (
              <EmptyState
                kind="no-data"
                title="No marts"
                description="A mart copies a lake table into the serving engine. You see marts whose source table you may SELECT."
              />
            )
          }
        />
      </Card>
      <CreateMartDialog open={creating} onOpenChange={setCreating} onCreated={(mart) => patch({ drawer: mart.name }, "push")} />
      <MartSlideOver mart={selected} onClose={() => patch({ drawer: null })} onQuery={query} />
    </PageBody>
  );
}
