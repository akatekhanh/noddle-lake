"use client";

import { useState } from "react";
import { Button, Card, ConfirmDialog, ErrorBanner, Skeleton, useToast } from "@/components/kit";
import { ClosureStatePill } from "@/features/billing/closure-card";
import { formatQuantity, METER_LABEL } from "@/features/billing/usage-view";
import type { Account } from "@/lib/api/types";
import { formatTimestamp } from "@/lib/format";
import { useClosures, useDecideClosure, usePlatformUsage } from "../ops-queries";
import { Facts } from "./facts";
import { RequestSupportDialog } from "./request-support-dialog";
import { formatMoney } from "@/features/billing/ledger/money";
import { useRatedUsage } from "./billing/queries";

const DAY_MS = 86_400_000;

/** Phase 11 on one account: its last 30 days of usage, an open closure, a support request. */
export function AccountOpsCards({ account }: { account: Account }) {
  return (
    <>
      <AccountUsageCard account={account} />
      <AccountClosureCard account={account} />
      <SupportCard account={account} />
    </>
  );
}

function AccountUsageCard({ account }: { account: Account }) {
  const [end] = useState(() => Math.ceil(Date.now() / DAY_MS) * DAY_MS);
  const usage = usePlatformUsage({ start_time: end - 30 * DAY_MS, end_time: end, group_by: ["meter"], account_id: account.id });
  const rated = useRatedUsage({ start_time: end - 30 * DAY_MS, end_time: end, group_by: ["meter"], account_id: account.id });
  const amount = new Map((rated.data?.rows ?? []).map((r) => [r.meter, r.amount_micros]));
  const priced = (meter: string, text: string) => (amount.has(meter) ? `${text} - ${formatMoney(amount.get(meter) ?? 0)}` : text);
  return (
    <Card
      title="Usage, last 30 days"
      description={rated.data ? `Metered quantities and rated amounts; ${formatMoney(rated.data.total_micros)} in all, before credits.` : "Metered quantities and rated amounts, before credits."}
    >
      {usage.isPending ? <Skeleton className="h-6 w-48" /> : null}
      {usage.error ? <ErrorBanner error={usage.error} onRetry={() => void usage.refetch()} /> : null}
      {usage.data ? (
        usage.data.rows.length === 0 ? (
          <p className="text-[13px] text-muted">No usage recorded.</p>
        ) : (
          <Facts items={usage.data.rows.map((r) => ({ label: METER_LABEL[r.meter] ?? r.meter, value: priced(r.meter, formatQuantity(r.quantity, r.unit)) }))} />
        )
      ) : null}
    </Card>
  );
}

function AccountClosureCard({ account }: { account: Account }) {
  const closures = useClosures();
  const decide = useDecideClosure();
  const { toast } = useToast();
  const [decision, setDecision] = useState<"confirm" | "cancel" | null>(null);
  const closure = closures.data?.find((c) => c.account_id === account.id);
  if (!closure) return null;
  return (
    <Card
      title="Closure"
      actions={
        <div className="flex gap-1.5">
          {closure.state === "requested" ? (
            <Button size="sm" variant="destructive" onClick={() => setDecision("confirm")}>
              Confirm
            </Button>
          ) : null}
          <Button size="sm" onClick={() => setDecision("cancel")}>
            Cancel closure
          </Button>
        </div>
      }
    >
      <Facts
        items={[
          { label: "State", value: <ClosureStatePill state={closure.state} /> },
          { label: "Requested", value: `${formatTimestamp(closure.requested_at)} by ${closure.requested_by}` },
          { label: "Reason", value: closure.reason || "-" },
          ...(closure.export_ends_at ? [{ label: "Export ends", value: formatTimestamp(closure.export_ends_at) }] : []),
        ]}
      />
      {decision ? (
        <ConfirmDialog
          open
          onOpenChange={(o) => (o ? undefined : setDecision(null))}
          title={decision === "confirm" ? "Confirm account closure" : "Cancel account closure"}
          tone={decision === "confirm" ? "destructive" : "default"}
          confirmLabel={decision === "confirm" ? "Confirm closure" : "Cancel closure"}
          description={decision === "confirm" ? "The account becomes read-only now and is deleted after a 30-day export window." : "The account stays (or becomes) active again."}
          pending={decide.isPending}
          error={decide.error}
          onConfirm={() =>
            decide.mutate(
              { accountId: account.id, decision },
              { onSuccess: () => (toast({ title: decision === "confirm" ? "Closure confirmed" : "Closure cancelled" }), setDecision(null)) },
            )
          }
        />
      ) : null}
    </Card>
  );
}

function SupportCard({ account }: { account: Account }) {
  const [open, setOpen] = useState(false);
  return (
    <Card
      title="Support access"
      description="Read-only access to this account's records after one of its admins approves; at most 72 hours."
      actions={
        <Button size="sm" onClick={() => setOpen(true)}>
          Request access
        </Button>
      }
    >
      <p className="text-xs text-muted">Requests and open grants are under Support.</p>
      <RequestSupportDialog open={open} onOpenChange={setOpen} accounts={[account]} accountId={account.id} />
    </Card>
  );
}
