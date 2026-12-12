"use client";

import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, Select, Textarea, useToast } from "@/components/kit";
import type { Account } from "@/lib/api/types";
import { useRequestSupport } from "../ops-queries";

type Props = { open: boolean; onOpenChange: (open: boolean) => void; accounts: Account[]; accountId?: string };

/** requestSupportAccess: account, reason, 1-72 hours; the account's admins approve or deny it. */
export function RequestSupportDialog({ open, onOpenChange, accounts, accountId }: Props) {
  const request = useRequestSupport();
  const { toast } = useToast();
  const [account, setAccount] = useState(accountId ?? "");
  const [reason, setReason] = useState("");
  const [hours, setHours] = useState("4");
  const n = Number(hours);
  const hoursError = Number.isInteger(n) && n >= 1 && n <= 72 ? null : "1 to 72 hours.";
  const ready = account !== "" && reason.trim() !== "" && hoursError === null;
  const close = (o: boolean) => {
    if (!o) {
      setReason("");
      request.reset();
    }
    onOpenChange(o);
  };
  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Request support access"
      description="Read-only access to the account's records, after one of its admins approves. Every read is in the account's audit log."
      dismissible={reason === ""}
      footer={
        <>
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button
            variant="primary"
            disabled={!ready}
            loading={request.isPending}
            onClick={() =>
              request.mutate(
                { account_id: account, reason: reason.trim(), duration_hours: n },
                {
                  onSuccess: () => {
                    toast({ title: "Support access requested", description: "The account's admins see it in their Billing area." });
                    close(false);
                  },
                },
              )
            }
          >
            Request
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        {request.error ? <ErrorBanner error={request.error} /> : null}
        {accountId ? null : (
          <Field id="support-account" label="Account">
            <Select id="support-account" aria-label="Account" value={account} placeholder="Choose an account" onValueChange={setAccount} options={accounts.map((a) => ({ value: a.id, label: a.name }))} />
          </Field>
        )}
        <Field id="support-reason" label="Reason" hint="The ticket or the problem; the account's admins read this.">
          <Textarea id="support-reason" rows={3} maxLength={500} value={reason} onChange={(e) => setReason(e.target.value)} />
        </Field>
        <Field id="support-hours" label="Duration (hours)" error={hoursError}>
          <Input id="support-hours" type="number" min={1} max={72} value={hours} onChange={(e) => setHours(e.target.value)} />
        </Field>
      </div>
    </Dialog>
  );
}
