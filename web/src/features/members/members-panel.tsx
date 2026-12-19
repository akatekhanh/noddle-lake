"use client";

import { useState } from "react";
import { Button, Card, DataTable, EmptyState, Toolbar, type Column } from "@/components/kit";
import { FilterChips, ListEmpty, PrincipalChip } from "@/components/patterns";
import { countBy, includesText } from "@/lib/format";
import type { WorkspaceLevel, WorkspaceMember } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import { AddMemberForm } from "./add-member-form";
import { LevelCell } from "./level-cell";
import { LEVELS, levelOf } from "./member-roles";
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
  const members = useWorkspaceMembers(workspace.id, view);
  const [removing, setRemoving] = useState<WorkspaceMember | null>(null);
  const { get, patch } = useUrlState();
  const q = get(`${urlPrefix}q`) ?? "";
  const level = LEVELS.find((l) => l.value === get(`${urlPrefix}level`))?.value ?? null;
  const all = members.data?.members;
  const counts = all ? countBy(all, levelOf) : {};
  const rows = all?.filter((m) => includesText(m.principal, q) && (!level || levelOf(m) === level));

  const columns: Column<WorkspaceMember>[] = [
    {
      id: "principal",
      header: "Principal",
      flex: true,
      cell: (row) => <PrincipalChip name={row.principal} />,
      sortValue: (row) => row.principal,
    },
    {
      id: "level",
      header: "Level",
      cell: (row) => <LevelCell workspaceId={workspace.id} member={row} editable={editable} />,
      sortValue: (row) => levelOf(row),
    },
  ];

  return (
    <div className="flex flex-col gap-3">
      {editable ? (
        <Card title="Add a member" description="A user or an account group; a group's members join with it.">
          <AddMemberForm workspaceId={workspace.id} workspaceName={workspace.name} />
        </Card>
      ) : null}
      <Card
        title={all ? `Members (${all.length})` : "Members"}
        description="Explicit members. The account's default workspace is also open to everyone, unlisted."
        flush
      >
        {all && all.length > 0 ? (
          <div className="border-b border-border px-3 pt-3">
            <Toolbar search={{ value: q, onChange: (value) => patch({ [`${urlPrefix}q`]: value, [`${urlPrefix}page`]: null }), placeholder: "Filter members" }}>
              <FilterChips<WorkspaceLevel>
                aria-label="Level"
                value={level}
                onChange={(next) => patch({ [`${urlPrefix}level`]: next, [`${urlPrefix}page`]: null })}
                options={LEVELS.map((l) => ({ value: l.value, label: l.label, count: counts[l.value] ?? 0 }))}
              />
            </Toolbar>
          </div>
        ) : null}
        <DataTable
          aria-label={`Members of ${workspace.name}`}
          urlPrefix={urlPrefix}
          columns={columns}
          rows={rows}
          rowActions={
            editable
              ? (row) => (
                  <Button size="sm" variant="ghost" aria-label={`Remove ${row.principal}`} onClick={() => setRemoving(row)}>
                    Remove
                  </Button>
                )
              : undefined
          }
          rowKey={(row) => row.principal}
          error={members.error}
          onRetry={() => void members.refetch()}
          defaultSort={{ id: "principal", desc: false }}
          empty={
            q || level ? (
              <ListEmpty filtered noun="members" onClear={() => patch({ [`${urlPrefix}q`]: null, [`${urlPrefix}level`]: null })} />
            ) : (
              <EmptyState kind="no-data" compact title="No listed members" description="Implicit members are not listed." />
            )
          }
        />
      </Card>
      <RemoveMemberDialog workspaceId={workspace.id} workspaceName={workspace.name} member={removing} onClose={() => setRemoving(null)} />
    </div>
  );
}
