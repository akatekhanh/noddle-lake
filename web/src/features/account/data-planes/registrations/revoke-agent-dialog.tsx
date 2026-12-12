"use client";

import { ConfirmDialog, useToast } from "@/components/kit";
import type { DataPlaneRegistration } from "@/lib/api/types";
import { useUpdateDataPlaneAgents } from "../../queries";

type Props = { target: { plane: DataPlaneRegistration; identity: string } | null; onClose: () => void };

/** Revokes an agent identity for good (updateDataPlaneAgents revoke), behind a confirmation. */
export function RevokeAgentDialog({ target, onClose }: Props) {
  const update = useUpdateDataPlaneAgents(target?.plane.id ?? "");
  const { toast } = useToast();

  const close = () => {
    update.reset();
    onClose();
  };

  return (
    <ConfirmDialog
      open={target !== null}
      onOpenChange={(open) => (open ? undefined : close())}
      title="Revoke agent"
      confirmLabel="Revoke"
      pending={update.isPending}
      error={update.error}
      onConfirm={() => {
        if (!target) return;
        update.mutate(
          { revoke: [target.identity] },
          {
            onSuccess: () => {
              toast({ title: `Agent ${target.identity} revoked.` });
              close();
            },
          },
        );
      }}
      description={
        target ? (
          <>
            <span className="font-mono">{target.identity}</span> is refused from now on: its stream to {target.plane.name} closes at once and its
            running jobs return to pending after their lease. A revoked identity is never accepted again.
          </>
        ) : null
      }
    />
  );
}
