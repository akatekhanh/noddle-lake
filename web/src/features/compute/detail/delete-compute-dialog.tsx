"use client";

import { ConfirmDialog, useToast } from "@/components/kit";
import type { Compute } from "@/lib/api/endpoints/compute";
import { useDeleteCompute } from "../queries";

type Props = { compute: Compute; open: boolean; onOpenChange: (open: boolean) => void; onDeleted: () => void };

/** IS_OWNER. Refused while it runs a job or a workflow task names it. */
export function DeleteComputeDialog({ compute, open, onOpenChange, onDeleted }: Props) {
  const remove = useDeleteCompute();
  const { toast } = useToast();
  return (
    <ConfirmDialog
      open={open}
      onOpenChange={(next) => {
        if (!next) remove.reset();
        onOpenChange(next);
      }}
      title="Delete compute"
      description={
        <>
          <span className="font-medium text-ink">{compute.name}</span> is stopped and deleted.
          {compute.run_mode === "attached" ? " Its compute principal is deactivated, so the cluster loses catalog access." : ""} A compute that runs a
          job, or that a workflow task names, is refused.
        </>
      }
      confirmLabel="Delete compute"
      pending={remove.isPending}
      error={remove.error}
      onConfirm={() =>
        remove.mutate(compute.id, {
          onSuccess: () => {
            toast({ title: `Compute ${compute.name} deleted.` });
            onOpenChange(false);
            onDeleted();
          },
        })
      }
    />
  );
}
