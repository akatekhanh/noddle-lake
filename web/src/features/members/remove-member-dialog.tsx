"use client";

import { ConfirmDialog, useToast } from "@/components/kit";
import type { WorkspaceMember } from "@/lib/api/types";
import { removeChange } from "./member-roles";
import { useUpdateWorkspaceMembers } from "./queries";

type Props = { workspaceId: string; workspaceName: string; member: WorkspaceMember | null; onClose: () => void };

export function RemoveMemberDialog({ workspaceId, workspaceName, member, onClose }: Props) {
  const update = useUpdateWorkspaceMembers(workspaceId);
  const { toast } = useToast();
  return (
    <ConfirmDialog
      open={member !== null}
      onOpenChange={(open) => {
        if (!open) {
          update.reset();
          onClose();
        }
      }}
      title="Remove member"
      description={
        <>
          <span className="font-medium text-ink">{member?.principal}</span> is removed from {workspaceName}. Every call they make in this
          workspace is refused from their next request, whatever their grants.
        </>
      }
      confirmLabel="Remove"
      pending={update.isPending}
      error={update.error}
      onConfirm={() => {
        if (!member) return;
        update.mutate([removeChange(member)], {
          onSuccess: () => {
            toast({ title: `${member.principal} removed from ${workspaceName}.` });
            onClose();
          },
        });
      }}
    />
  );
}
