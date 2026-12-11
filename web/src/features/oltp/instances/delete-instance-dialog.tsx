"use client";

import { ConfirmDialog, useToast } from "@/components/kit";
import type { DatabaseInstance } from "@/lib/api/types";
import { useDeleteInstance } from "../queries";

type Props = { instance: DatabaseInstance; open: boolean; onOpenChange: (open: boolean) => void; onDeleted: () => void };

/** Owner only. Refused while the instance still has synced tables or change feeds. */
export function DeleteInstanceDialog({ instance, open, onOpenChange, onDeleted }: Props) {
  const remove = useDeleteInstance();
  const { toast } = useToast();
  return (
    <ConfirmDialog
      open={open}
      onOpenChange={(next) => {
        if (!next) remove.reset();
        onOpenChange(next);
      }}
      title="Delete database instance"
      description={
        <>
          Instance <span className="font-medium text-ink">{instance.name}</span> is forgotten and its Postgres database{" "}
          <span className="font-mono text-xs">{instance.database}</span> is dropped with every row in it. Delete its synced tables and
          change feeds first; an instance that still has them is refused.
        </>
      }
      confirmLabel="Delete instance"
      pending={remove.isPending}
      error={remove.error}
      onConfirm={() =>
        remove.mutate(instance.name, {
          onSuccess: () => {
            toast({ title: `Instance ${instance.name} deleted; its database is being dropped.` });
            onOpenChange(false);
            onDeleted();
          },
        })
      }
    />
  );
}
