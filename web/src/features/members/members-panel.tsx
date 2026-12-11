"use client";

import { useState } from "react";
import { Button, Card, DataTable, EmptyState, type Column } from "@/components/kit";
import type { WorkspaceMember } from "@/lib/api/types";
import { useSession } from "@/lib/session/session-context";
import { AddMemberForm } from "./add-member-form";
import { LevelCell } from "./level-cell";
import { levelOf } from "./member-roles";
import { useWorkspaceMembers, type MembersView } from "./queries";
import { RemoveMemberDialog } from "./remove-member-dialog";

type Props = {
  workspace: { id: string; name: string };
  /** WORKSPACE_ADMIN (or account admin): add, remove and change levels. */
  editable: boolean;
  /** Prefix for the table's URL params when the panel shares a page. */
  urlPrefix?: string;
  /** "account" lists through the account console's operation (ACCOUNT_ADMIN, any workspace). */
  view?: MembersView;
};

/**
 * Explicit members of one workspace (admin_scopes.workspace). The workspace
 * view needs MEMBER of it; the account view needs ACCOUNT_ADMIN, since an
 * account admin is not a member of every workspace.
 */
export function MembersPanel({ workspace, editable, urlPrefix = "mem_", view = "workspace" }: Props) {
  const { principal: me } = useSession();
  const members = useWorkspaceMembers(workspace.id, view);
  const [removing, setRemoving] = useState<WorkspaceMember | null>(null);

  const columns: Column<WorkspaceMember>[] = [
    {
      id: "principal",
      header: "Principal",
      flex: true,
      cell: (row) => <span className="font-medium break-words text-ink">{row.principal}</span>,
      sortValue: (row) => row.principal,
      flags: (row) => (row.principal === me ? ["you"] : []),
    },
    {
      id: "level",
      header: "Level",
      cell: (row) => <LevelCell workspaceId={workspace.id} member={row} editable={editable} />,
      sortValue: (row) => levelOf(row),
    },
  ];
  if (editable) {
    columns.push({
      id: "remove",
      header: "",
      cell: (row) => (
        <Button size="sm" variant="ghost" aria-label={`Remove ${row.principal}`} onClick={() => setRemoving(row)}>
          Remove
        </Button>
      ),
    });
  }

  return (
    <div className="flex flex-col gap-3">
      {editable ? (
        <Card title="Add a member" description="A user or an account group; a group's members join with it.">
          <AddMemberForm workspaceId={workspace.id} workspaceName={workspace.name} />
        </Card>
      ) : null}
      <Card title="Members" description="Explicit members. The account's default workspace is also open to everyone, unlisted." flush>
        <DataTable
          aria-label={`Members of ${workspace.name}`}
          urlPrefix={urlPrefix}
          columns={columns}
          rows={members.data?.members}
          rowKey={(row) => row.principal}
          error={members.error}
          onRetry={() => void members.refetch()}
          defaultSort={{ id: "principal", desc: false }}
          empty={<EmptyState kind="no-data" compact title="No listed members" description="Implicit members are not listed." />}
        />
      </Card>
      <RemoveMemberDialog workspaceId={workspace.id} workspaceName={workspace.name} member={removing} onClose={() => setRemoving(null)} />
    </div>
  );
}
