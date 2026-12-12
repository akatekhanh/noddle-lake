"use client";

import { Building2, Plus } from "lucide-react";
import Link from "next/link";
import { useState } from "react";
import { Button, Card, DataTable, EmptyState, PageBody, PageHeader, Toolbar, type Column } from "@/components/kit";
import { workspaceRoot } from "@/consoles/workspace/areas";
import { formatCount, formatTimestamp, includesText } from "@/lib/format";
import type { AccountWorkspace } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import { AccountOverviewCard } from "../overview/account-overview-card";
import { useAccountWorkspaces } from "../queries";
import { CreateWorkspaceDialog } from "./create-workspace-dialog";
import { MembersSlideOver } from "./members-slide-over";

const columns: Column<AccountWorkspace>[] = [
  { id: "name", header: "Name", flex: true, cell: (row) => <span className="font-medium break-words text-ink">{row.name}</span>, sortValue: (row) => row.name },
  { id: "members", header: "Members", numeric: true, cell: (row) => formatCount(row.member_count), sortValue: (row) => row.member_count },
  { id: "admins", header: "Admins", numeric: true, cell: (row) => formatCount(row.admin_count), sortValue: (row) => row.admin_count },
  { id: "created_by", header: "Created by", cell: (row) => row.created_by, sortValue: (row) => row.created_by, hideBelow: "md" },
  { id: "created", header: "Created", numeric: true, cell: (row) => formatTimestamp(row.created_at), sortValue: (row) => row.created_at, hideBelow: "md" },
  {
    id: "open",
    header: "",
    cell: (row) => (
      <Link
        href={`${workspaceRoot(row.name)}/catalog`}
        onClick={(event) => event.stopPropagation()}
        className="text-xs font-medium text-accent underline decoration-accent/40 underline-offset-4 hover:decoration-accent"
      >
        Open
      </Link>
    ),
  },
];

/** /account/workspaces: every workspace of the account with member counts; members in a slide-over. */
export function WorkspacesPage() {
  const workspaces = useAccountWorkspaces();
  const { get, patch } = useUrlState();
  const [creating, setCreating] = useState(false);
  const filter = get("q") ?? "";
  const selected = workspaces.data?.find((w) => w.id === get("drawer"));
  const rows = workspaces.data?.filter((w) => includesText(w.name, filter));

  return (
    <PageBody>
      <PageHeader
        title="Workspaces"
        icon={Building2}
        description="Every workspace of the account. Counts are explicit members; the default workspace is also open to everyone. A new workspace is attached to the account's metastore and you become its workspace admin."
        actions={
          <Button variant="primary" icon={Plus} onClick={() => setCreating(true)}>
            Create workspace
          </Button>
        }
      />
      <div className="pb-4">
        <AccountOverviewCard />
      </div>
      <Toolbar search={{ value: filter, onChange: (value) => patch({ q: value, page: null }), placeholder: "Filter workspaces" }} />
      <Card flush>
        <DataTable
          aria-label="Workspaces"
          columns={columns}
          rows={rows}
          rowKey={(row) => row.id}
          error={workspaces.error}
          onRetry={() => void workspaces.refetch()}
          onRowClick={(row) => patch({ drawer: row.id }, "push")}
          defaultSort={{ id: "name", desc: false }}
          empty={
            filter ? (
              <EmptyState kind="no-matches" description={`No workspace name contains "${filter}".`} />
            ) : (
              <EmptyState kind="no-data" title="No workspaces" description="Create the first workspace of the account." />
            )
          }
        />
      </Card>
      <CreateWorkspaceDialog open={creating} onOpenChange={setCreating} />
      <MembersSlideOver workspace={selected ?? null} onClose={() => patch({ drawer: null })} />
    </PageBody>
  );
}
