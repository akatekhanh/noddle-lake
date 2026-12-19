"use client";

import { Building2, Plus } from "lucide-react";
import Link from "next/link";
import { useState } from "react";
import { Button, Card, DataTable, PageBody, PageHeader, Toolbar, type Column } from "@/components/kit";
import { CopyButton, FilterTiles, ListEmpty, NameCell, PrincipalChip, RelativeTime, useListShortcuts } from "@/components/patterns";
import { workspaceRoot } from "@/consoles/workspace/areas";
import { formatCount, includesText } from "@/lib/format";
import type { AccountWorkspace } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import { AccountOverviewCard } from "../overview/account-overview-card";
import { useAccountWorkspaces } from "../queries";
import { CreateWorkspaceDialog } from "./create-workspace-dialog";
import { MembersSlideOver } from "./members-slide-over";

const columns: Column<AccountWorkspace>[] = [
  {
    id: "name",
    header: "Name",
    flex: true,
    cell: (row) => (
      <NameCell
        name={row.name}
        secondary={
          <>
            <span className="font-mono">{row.deployment_name}</span>
            {row.data_plane_id ? null : <span>no data plane yet</span>}
          </>
        }
      />
    ),
    sortValue: (row) => row.name,
    flags: (row) => (row.admin_count === 0 ? ["no admin"] : []),
  },
  { id: "members", header: "Members", numeric: true, cell: (row) => formatCount(row.member_count), sortValue: (row) => row.member_count },
  { id: "admins", header: "Admins", numeric: true, cell: (row) => formatCount(row.admin_count), sortValue: (row) => row.admin_count },
  { id: "created_by", header: "Created by", cell: (row) => <PrincipalChip name={row.created_by} />, sortValue: (row) => row.created_by, hideBelow: "md" },
  { id: "created", header: "Created", cell: (row) => <RelativeTime ms={row.created_at} />, sortValue: (row) => row.created_at, hideBelow: "md" },
];

function rowActions(row: AccountWorkspace) {
  return (
    <>
      <CopyButton value={row.id} label={`Copy id of ${row.name}`} />
      <Link
        href={`${workspaceRoot(row.name)}/catalog`}
        onClick={(event) => event.stopPropagation()}
        className="px-1 text-xs font-medium text-accent underline decoration-accent/40 underline-offset-4 hover:decoration-accent"
      >
        Open
      </Link>
    </>
  );
}

type View = "no_admin" | "unplaced";

/**
 * /account/workspaces: every workspace of the account with member counts,
 * tiles for workspaces without an admin or a data plane (?view=), filter
 * (?q=), members in a slide-over (?drawer=). `n` creates.
 */
export function WorkspacesPage() {
  const workspaces = useAccountWorkspaces();
  const { get, patch } = useUrlState();
  const [creating, setCreating] = useState(false);
  useListShortcuts({ onNew: () => setCreating(true) });
  const filter = get("q") ?? "";
  const view = (["no_admin", "unplaced"] as const).find((v) => v === get("view")) ?? null;
  const all = workspaces.data;
  const selected = all?.find((w) => w.id === get("drawer"));
  const inView = (w: AccountWorkspace, v: View) => (v === "no_admin" ? w.admin_count === 0 : !w.data_plane_id);
  const rows = all?.filter((w) => (includesText(w.name, filter) || includesText(w.deployment_name, filter)) && (!view || inView(w, view)));
  const create = (
    <Button variant="primary" icon={Plus} onClick={() => setCreating(true)} aria-keyshortcuts="n">
      Create workspace
    </Button>
  );

  return (
    <PageBody>
      <PageHeader
        title="Workspaces"
        icon={Building2}
        description="Every workspace of the account. Counts are explicit members; the default workspace is also open to everyone. A new workspace is attached to the account's metastore and you become its workspace admin."
        actions={create}
      />
      <div className="pb-4">
        <AccountOverviewCard />
      </div>
      <FilterTiles<View>
        aria-label="Workspaces"
        value={view}
        onChange={(next) => patch({ view: next, page: null })}
        tiles={[
          { value: null, label: "Workspaces", count: all?.length, hint: all ? `${formatCount(all.reduce((n, w) => n + w.member_count, 0))} member rows` : undefined },
          { value: "no_admin", label: "Without an admin", count: all?.filter((w) => inView(w, "no_admin")).length, alert: true },
          { value: "unplaced", label: "No data plane", count: all?.filter((w) => inView(w, "unplaced")).length },
        ]}
      />
      <Toolbar search={{ value: filter, onChange: (value) => patch({ q: value, page: null }), placeholder: "Filter by name or host label" }} />
      <Card flush>
        <DataTable
          aria-label="Workspaces"
          columns={columns}
          rows={rows}
          rowKey={(row) => row.id}
          error={workspaces.error}
          onRetry={() => void workspaces.refetch()}
          onRowClick={(row) => patch({ drawer: row.id }, "push")}
          activeKey={selected?.id ?? null}
          rowActions={rowActions}
          defaultSort={{ id: "name", desc: false }}
          empty={
            <ListEmpty
              filtered={Boolean(filter || view)}
              noun="workspaces"
              onClear={() => patch({ q: null, view: null, page: null })}
              description="Create the first workspace of the account."
              action={create}
            />
          }
        />
      </Card>
      <CreateWorkspaceDialog open={creating} onOpenChange={setCreating} />
      <MembersSlideOver workspace={selected ?? null} onClose={() => patch({ drawer: null })} />
    </PageBody>
  );
}
