"use client";

import { useState } from "react";
import { Button, ConfirmDialog, DataTable, EmptyState, useToast, type Column } from "@/components/kit";
import type { ScimMember } from "@/lib/api/types";
import { useRemoveGroupMember } from "../queries";

type Props = { groupId: string; groupName: string; members: ScimMember[] | undefined };

/** Members of a group, each removable after a confirmation. */
export function GroupMembersTable({ groupId, groupName, members }: Props) {
  const [removing, setRemoving] = useState<string | null>(null);
  const remove = useRemoveGroupMember(groupId);
  const { toast } = useToast();
  const columns: Column<ScimMember>[] = [
    {
      id: "name",
      header: "Member",
      flex: true,
      cell: (row) => <span className="font-medium break-words text-ink">{row.display ?? row.value}</span>,
      sortValue: (row) => row.value,
    },
    {
      id: "remove",
      header: "",
      cell: (row) => (
        <Button size="sm" variant="ghost" aria-label={`Remove ${row.value}`} onClick={() => setRemoving(row.value)}>
          Remove
        </Button>
      ),
    },
  ];
  return (
    <>
      <DataTable
        aria-label={`Members of ${groupName}`}
        urlPrefix="gm_"
        columns={columns}
        rows={members}
        rowKey={(row) => row.value}
        defaultSort={{ id: "name", desc: false }}
        empty={<EmptyState kind="no-data" compact title="No members" description="Add users to give them what the group is granted." />}
      />
      <ConfirmDialog
        open={removing !== null}
        onOpenChange={(open) => {
          if (!open) {
            remove.reset();
            setRemoving(null);
          }
        }}
        title="Remove from group"
        description={
          <>
            <span className="font-medium text-ink">{removing}</span> leaves {groupName} and loses every grant and workspace membership
            held through it on their next request.
          </>
        }
        confirmLabel="Remove"
        pending={remove.isPending}
        error={remove.error}
        onConfirm={() => {
          if (!removing) return;
          remove.mutate(removing, {
            onSuccess: () => {
              toast({ title: `${removing} removed from ${groupName}.` });
              setRemoving(null);
            },
          });
        }}
      />
    </>
  );
}
