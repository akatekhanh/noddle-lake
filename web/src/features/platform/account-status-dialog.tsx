"use client";

import { ConfirmDialog, useToast } from "@/components/kit";
import type { Account } from "@/lib/api/types";
import { useUpdateAccount } from "./queries";

type Props = { account: Account; open: boolean; onOpenChange: (open: boolean) => void };

/** Suspend or reactivate (updateAccount status), always behind a confirmation. */
export function AccountStatusDialog({ account, open, onOpenChange }: Props) {
  const update = useUpdateAccount(account.id);
  const { toast } = useToast();
  const suspending = account.status === "active";

  const close = (next: boolean) => {
    if (!next) update.reset();
    onOpenChange(next);
  };

  const confirm = () =>
    update.mutate(
      { status: suspending ? "suspended" : "active" },
      {
        onSuccess: () => {
          toast({ title: suspending ? `Account ${account.name} suspended.` : `Account ${account.name} reactivated.` });
          close(false);
        },
      },
    );

  return (
    <ConfirmDialog
      open={open}
      onOpenChange={close}
      title={suspending ? "Suspend account" : "Reactivate account"}
      confirmLabel={suspending ? "Suspend" : "Reactivate"}
      tone={suspending ? "destructive" : "default"}
      pending={update.isPending}
      error={update.error}
      onConfirm={confirm}
      description={
        suspending ? (
          <>
            Every call of <span className="font-mono">{account.name}</span>&apos;s principals is refused with PERMISSION_DENIED and its jobs are no
            longer offered to agents. Nothing is deleted.
          </>
        ) : (
          <>
            <span className="font-mono">{account.name}</span> is restored as it was: its principals can call again and its jobs are offered to
            agents.
          </>
        )
      }
    />
  );
}
