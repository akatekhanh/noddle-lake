"use client";

import { useMutation } from "@tanstack/react-query";
import { ConfirmDialog, useToast } from "@/components/kit";
import { message } from "@/lib/api/errors";
import type { AclWriter } from "./acl-panel";

export type AclRevokeTarget = { principal: string; level: string };

type Props = { target: AclRevokeTarget | null; onClose: () => void; objectLabel: string; writer: AclWriter };

export function AclRevokeDialog({ target, onClose, objectLabel, writer }: Props) {
  const update = useMutation({ mutationFn: writer.update, onSuccess: writer.onUpdated });
  const { toast } = useToast();
  return (
    <ConfirmDialog
      open={target !== null}
      onOpenChange={(open) => {
        if (!open) {
          update.reset();
          onClose();
        }
      }}
      title="Revoke access"
      description={
        <>
          <span className="font-medium text-ink">{target?.principal}</span> loses {target?.level} on {objectLabel}. Their next request is
          checked without it.
        </>
      }
      confirmLabel="Revoke"
      pending={update.isPending}
      error={update.error}
      onConfirm={() => {
        if (!target) return;
        update.mutate([{ principal: target.principal, remove: [target.level] }], {
          onSuccess: () => {
            toast({ title: message("privileges_updated") });
            onClose();
          },
        });
      }}
    />
  );
}
