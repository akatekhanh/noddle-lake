"use client";

import { Plus } from "lucide-react";
import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, Select, Textarea, useToast } from "@/components/kit";
import { CreditsTable } from "@/features/billing/ledger/credits-table";
import { parseMoney } from "@/features/billing/ledger/money";
import type { Account } from "@/lib/api/types";
import { useCredits, useGrantCredit } from "./queries";

const DAY_MS = 86_400_000;

const KINDS = [
  { value: "promotion", label: "Promotion" },
  { value: "trial", label: "Trial" },
];

function GrantDialog({ accounts, onClose }: { accounts: Account[]; onClose: () => void }) {
  const grant = useGrantCredit();
  const { toast } = useToast();
  const [account, setAccount] = useState("");
  const [kind, setKind] = useState<"promotion" | "trial">("promotion");
  const [amount, setAmount] = useState("");
  const [days, setDays] = useState("90");
  const [reason, setReason] = useState("");
  const micros = parseMoney(amount);
  const n = Number(days);
  const ready = account !== "" && micros !== null && micros > 0 && Number.isInteger(n) && n >= 1 && n <= 1095 && reason.trim() !== "";
  return (
    <Dialog
      open
      onOpenChange={(o) => (o ? undefined : onClose())}
      title="Grant credit"
      description="Invoices draw credits down, the earliest expiry first."
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button
            variant="primary"
            disabled={!ready}
            loading={grant.isPending}
            onClick={() =>
              grant.mutate(
                { account_id: account, kind, amount_micros: micros!, expires_at: Date.now() + n * DAY_MS, reason: reason.trim() },
                {
                  onSuccess: () => {
                    toast({ title: "Credit granted" });
                    onClose();
                  },
                },
              )
            }
          >
            Grant
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        {grant.error ? <ErrorBanner error={grant.error} /> : null}
        <Field id="credit-account" label="Account">
          <Select id="credit-account" aria-label="Account" value={account} placeholder="Choose an account" onValueChange={setAccount} options={accounts.map((a) => ({ value: a.id, label: a.name }))} />
        </Field>
        <Field id="credit-kind" label="Kind">
          <Select id="credit-kind" aria-label="Kind" value={kind} onValueChange={(v) => setKind(v as "promotion" | "trial")} options={KINDS} />
        </Field>
        <Field id="credit-amount" label="Amount" hint="To the cent.">
          <Input id="credit-amount" inputMode="decimal" value={amount} onChange={(e) => setAmount(e.target.value)} />
        </Field>
        <Field id="credit-days" label="Expires after (days)">
          <Input id="credit-days" type="number" min={1} max={1095} value={days} onChange={(e) => setDays(e.target.value)} />
        </Field>
        <Field id="credit-reason" label="Reason">
          <Textarea id="credit-reason" rows={2} maxLength={500} value={reason} onChange={(e) => setReason(e.target.value)} />
        </Field>
      </div>
    </Dialog>
  );
}

export function PlatformCredits({ accounts }: { accounts: Account[] }) {
  const credits = useCredits();
  const [granting, setGranting] = useState(false);
  const names = new Map(accounts.map((a) => [a.id, a.name]));
  return (
    <div className="flex flex-col gap-3">
      <div className="flex justify-end">
        <Button icon={Plus} variant="primary" onClick={() => setGranting(true)}>
          Grant credit
        </Button>
      </div>
      <CreditsTable credits={credits.data} error={credits.error} onRetry={() => void credits.refetch()} accountName={(id) => names.get(id) ?? id} />
      {granting ? <GrantDialog accounts={accounts} onClose={() => setGranting(false)} /> : null}
    </div>
  );
}
