"use client";

import { ConfirmDialog, useToast } from "@/components/kit";
import { message } from "@/lib/api/errors";
import type { SecurableType } from "@/lib/api/types";
import { useUpdatePermissions } from "./queries";

export type RevokeTarget = { principal: string; privileges: string[] };

type Props = {
  target: RevokeTarget | null;
  onClose: () => void;
  type: SecurableType;
  fullName: string;
};

export function RevokeDialog({ target, onClose, type, fullName }: Props) {
  const update = useUpdatePermissions(type, fullName);
  const { toast } = useToast();
  const list = target?.privileges.join(", ") ?? "";

  return (
    <ConfirmDialog
      open={target !== null}
      onOpenChange={(open) => {
        if (!open) {
          update.reset();
          onClose();
        }
      }}
      title="Revoke privileges"
      description={
        <>
          <span className="font-medium text-ink">{target?.principal}</span> loses {list} on {type}{" "}
          <span className="font-mono text-xs">{fullName}</span>. Their next request is checked without it.
        </>
      }
      confirmLabel="Revoke"
      pending={update.isPending}
      error={update.error}
      onConfirm={() => {
        if (!target) return;
        update.mutate([{ principal: target.principal, remove: target.privileges }], {
          onSuccess: () => {
            toast({ title: message("privileges_updated") });
            onClose();
          },
        });
      }}
    />
  );
}
