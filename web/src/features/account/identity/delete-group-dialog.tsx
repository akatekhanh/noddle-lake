"use client";

import { ConfirmDialog, useToast } from "@/components/kit";
import type { ScimGroup } from "@/lib/api/types";
import { useDeleteGroup } from "../queries";

type Props = { group: ScimGroup | null; open: boolean; onOpenChange: (open: boolean) => void; onDeleted: () => void };

export function DeleteGroupDialog({ group, open, onOpenChange, onDeleted }: Props) {
  const remove = useDeleteGroup();
  const { toast } = useToast();
  const count = group?.members.length ?? 0;
  return (
    <ConfirmDialog
      open={open}
      onOpenChange={(next) => {
        if (!next) remove.reset();
        onOpenChange(next);
      }}
      title="Delete group"
      description={
        <>
          Group <span className="font-medium text-ink">{group?.displayName}</span> and its {count === 1 ? "1 membership" : `${count} memberships`}{" "}
          are removed. Every grant, workspace membership and instance permission naming the group stops applying, so its members lose
          that access on their next request. This cannot be undone.
        </>
      }
      confirmLabel="Delete group"
      pending={remove.isPending}
      error={remove.error}
      onConfirm={() => {
        if (!group) return;
        remove.mutate(group.id, {
          onSuccess: () => {
            toast({ title: `Group ${group.displayName} deleted.` });
            onOpenChange(false);
            onDeleted();
          },
        });
      }}
    />
  );
}
