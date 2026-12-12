"use client";

import { useState } from "react";
import { Button, Card, ConfirmDialog, Dialog, ErrorBanner, Field, Skeleton, StatusPill, Textarea, useToast } from "@/components/kit";
import { formatTimestamp } from "@/lib/format";
import type { AccountClosure, ClosureState } from "@/lib/api/endpoints/platform-ops";
import { useAccountClosure, useRequestClosure, useWithdrawClosure } from "./queries";

// Account lifecycle (business-spec platform_operations.lifecycle): an
// account admin asks, a platform admin confirms; the account is then
// closing - read-only, with an export window - and deleted after it.

const PILL: Record<ClosureState, { status: string; label: string }> = {
  requested: { status: "pending", label: "Requested" },
  confirmed: { status: "running", label: "Closing" },
  withdrawn: { status: "cancelled", label: "Withdrawn" },
  cancelled: { status: "cancelled", label: "Cancelled" },
  deleted: { status: "failed", label: "Deleted" },
};

export function ClosureStatePill({ state }: { state: ClosureState }) {
  return <StatusPill status={PILL[state].status} label={PILL[state].label} />;
}

function ClosureFacts({ closure }: { closure: AccountClosure }) {
  const facts = [
    { label: "State", value: <ClosureStatePill state={closure.state} /> },
    { label: "Requested", value: `${formatTimestamp(closure.requested_at)} by ${closure.requested_by}` },
    { label: "Reason", value: closure.reason || "-" },
    ...(closure.confirmed_at ? [{ label: "Confirmed", value: `${formatTimestamp(closure.confirmed_at)} by ${closure.confirmed_by ?? "-"}` }] : []),
    ...(closure.export_ends_at ? [{ label: "Export window ends", value: formatTimestamp(closure.export_ends_at) }] : []),
  ];
  return (
    <dl className="grid grid-cols-1 gap-x-6 gap-y-2.5 sm:grid-cols-[max-content_1fr]">
      {facts.map((f) => (
        <div key={f.label} className="contents">
          <dt className="text-xs text-muted">{f.label}</dt>
          <dd className="text-[13px] break-words text-foreground">{f.value}</dd>
        </div>
      ))}
    </dl>
  );
}

export function ClosureCard() {
  const closure = useAccountClosure();
  const request = useRequestClosure();
  const withdraw = useWithdrawClosure();
  const { toast } = useToast();
  const [asking, setAsking] = useState(false);
  const [withdrawing, setWithdrawing] = useState(false);
  const [reason, setReason] = useState("");
  const current = closure.data ?? null;
  const open = current !== null && (current.state === "requested" || current.state === "confirmed");
  return (
    <Card
      title="Close this account"
      description="Closing is asked here and confirmed by the platform. A closing account is read-only for 30 days so you can export your data; then it is deleted."
      actions={
        current?.state === "requested" ? (
          <Button size="sm" onClick={() => setWithdrawing(true)}>
            Withdraw request
          </Button>
        ) : !open && closure.isSuccess ? (
          <Button size="sm" variant="destructive" onClick={() => setAsking(true)}>
            Request closure
          </Button>
        ) : null
      }
    >
      {closure.isPending ? <Skeleton className="h-6 w-48" /> : null}
      {closure.error ? <ErrorBanner error={closure.error} onRetry={() => void closure.refetch()} /> : null}
      {current ? <ClosureFacts closure={current} /> : closure.isSuccess ? <p className="text-[13px] text-muted">No closure has been requested.</p> : null}
      <Dialog
        open={asking}
        onOpenChange={setAsking}
        title="Request account closure"
        description="A platform admin confirms the request. Until then you can withdraw it."
        dismissible={reason === ""}
        footer={
          <>
            <Button onClick={() => setAsking(false)}>Keep the account</Button>
            <Button
              variant="destructive"
              loading={request.isPending}
              onClick={() =>
                request.mutate(reason.trim(), {
                  onSuccess: () => {
                    toast({ title: "Closure requested" });
                    setAsking(false);
                    setReason("");
                  },
                })
              }
            >
              Request closure
            </Button>
          </>
        }
      >
        <div className="flex flex-col gap-3">
          {request.error ? <ErrorBanner error={request.error} /> : null}
          <Field id="closure-reason" label="Reason" hint="Optional; shown to the platform admins.">
            <Textarea id="closure-reason" rows={3} maxLength={500} value={reason} onChange={(e) => setReason(e.target.value)} />
          </Field>
        </div>
      </Dialog>
      <ConfirmDialog
        open={withdrawing}
        onOpenChange={setWithdrawing}
        title="Withdraw the closure request"
        description="The account stays as it is."
        tone="default"
        confirmLabel="Withdraw"
        pending={withdraw.isPending}
        error={withdraw.error}
        onConfirm={() => withdraw.mutate(undefined, { onSuccess: () => setWithdrawing(false) })}
      />
    </Card>
  );
}
