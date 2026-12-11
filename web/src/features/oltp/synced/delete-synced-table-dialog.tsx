"use client";

import { ConfirmDialog, useToast } from "@/components/kit";
import type { SyncedTable } from "@/lib/api/types";
import { useDeleteSyncedTable } from "../queries";

type Props = { instance: string; table: SyncedTable | null; onClose: () => void };

export function DeleteSyncedTableDialog({ instance, table, onClose }: Props) {
  const remove = useDeleteSyncedTable(instance);
  const { toast } = useToast();
  return (
    <ConfirmDialog
      open={table !== null}
      onOpenChange={(open) => {
        if (!open) {
          remove.reset();
          onClose();
        }
      }}
      title="Delete synced table"
      description={
        <>
          The Postgres table <span className="font-mono text-xs">{table?.target_table}</span> is dropped from instance {instance}, with
          its rows; anything reading it there breaks. The lake table <span className="font-mono text-xs">{table?.source_table}</span> is not
          touched.
        </>
      }
      confirmLabel="Delete and drop"
      pending={remove.isPending}
      error={remove.error}
      onConfirm={() => {
        if (!table) return;
        remove.mutate(table.id, {
          onSuccess: () => {
            toast({ title: `Synced table deleted; ${table.target_table} is being dropped.` });
            onClose();
          },
        });
      }}
    />
  );
}
