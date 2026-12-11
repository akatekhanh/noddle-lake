"use client";

import { ConfirmDialog, useToast } from "@/components/kit";
import type { ChangeFeed } from "@/lib/api/types";
import { useDeleteChangeFeed } from "../queries";

type Props = { instance: string; feed: ChangeFeed | null; onClose: () => void };

export function DeleteChangeFeedDialog({ instance, feed, onClose }: Props) {
  const remove = useDeleteChangeFeed(instance);
  const { toast } = useToast();
  return (
    <ConfirmDialog
      open={feed !== null}
      onOpenChange={(open) => {
        if (!open) {
          remove.reset();
          onClose();
        }
      }}
      title="Delete change feed"
      description={
        <>
          The replication slot and publication <span className="font-mono text-xs">{feed?.slot_name}</span> are dropped from instance{" "}
          {instance}; changes to <span className="font-mono text-xs">{feed?.source_table}</span> after that are not captured. Rows already
          in <span className="font-mono text-xs">{feed?.target_table}</span> stay.
        </>
      }
      confirmLabel="Delete and drop slot"
      pending={remove.isPending}
      error={remove.error}
      onConfirm={() => {
        if (!feed) return;
        remove.mutate(feed.id, {
          onSuccess: () => {
            toast({ title: `Change feed deleted; slot ${feed.slot_name} is being dropped.` });
            onClose();
          },
        });
      }}
    />
  );
}
