"use client";

import { useState } from "react";
import { Button, DataTable, EmptyState, ErrorBanner, Field, Input, Select, SlideOver, Skeleton, Textarea, useToast, type Column } from "@/components/kit";
import { PLAN_LABEL, cycleLabel, dayLabel, formatMoney } from "@/features/billing/ledger/money";
import { MODE_LABEL } from "@/features/tenancy/labels";
import type { AccountBilling, BillingAccountLine, Plan } from "@/lib/api/endpoints/billing-ledger";
import { formatTimestamp } from "@/lib/format";
import { useUrlState } from "@/lib/url-state";
import { Facts } from "../facts";
import { useBillingAccount, useBillingAccounts, useSetAccountPlan, useSetDunningHold } from "./queries";

// Every account's billing: plan, this cycle's rated amount, credits and
// balance; the slide-over changes the plan or holds dunning (BILLING_ADMIN).

const DAY_MS = 86_400_000;

const PLANS = Object.entries(PLAN_LABEL).map(([value, label]) => ({ value, label }));

const columns: Column<BillingAccountLine>[] = [
  {
    id: "account",
    header: "Account",
    flex: true,
    cell: (l) => (
      <div className="flex flex-col">
        <span>{l.account.name}</span>
        <span className="text-xs text-muted">
          {MODE_LABEL[l.account.mode] ?? l.account.mode} - {l.account.status}
        </span>
      </div>
    ),
    flags: (l) => [...(l.suspended_for ? [`suspended: ${l.suspended_for.replace("_", " ")}`] : []), ...(l.payment_method ? [] : ["no payment method"])],
    sortValue: (l) => l.account.name,
  },
  { id: "plan", header: "Plan", hideBelow: "sm", cell: (l) => PLAN_LABEL[l.plan.plan] ?? l.plan.plan, sortValue: (l) => l.plan.plan },
  { id: "mtd", header: "Month to date", numeric: true, cell: (l) => formatMoney(l.month_to_date_micros), sortValue: (l) => l.month_to_date_micros },
  { id: "credits", header: "Credits left", numeric: true, hideBelow: "md", cell: (l) => formatMoney(l.credits_remaining_micros), sortValue: (l) => l.credits_remaining_micros },
  {
    id: "due",
    header: "Balance due",
    numeric: true,
    cell: (l) => (l.oldest_overdue_days ? `${formatMoney(l.balance_due_micros)} (${l.oldest_overdue_days} d late)` : formatMoney(l.balance_due_micros)),
    sortValue: (l) => l.balance_due_micros,
  },
];

function PlanForm({ b }: { b: AccountBilling }) {
  const set = useSetAccountPlan();
  const { toast } = useToast();
  const [plan, setPlan] = useState<Plan>(b.plan.plan);
  const [book, setBook] = useState(b.plan.plan === "enterprise" ? b.plan.book : "");
  const ready = plan !== "enterprise" || book.trim() !== "";
  return (
    <div className="flex flex-col gap-3">
      <h3 className="text-[13px] font-medium">Change plan (from the next hour)</h3>
      {set.error ? <ErrorBanner error={set.error} /> : null}
      <Field id="bill-plan" label="Plan">
        <Select id="bill-plan" aria-label="Plan" value={plan} onValueChange={(v) => setPlan(v as Plan)} options={PLANS} />
      </Field>
      {plan === "enterprise" ? (
        <Field id="bill-book" label="Custom price book" hint="An existing book with a version for this account's mode.">
          <Input id="bill-book" value={book} onChange={(e) => setBook(e.target.value)} />
        </Field>
      ) : null}
      <div>
        <Button
          variant="primary"
          disabled={!ready}
          loading={set.isPending}
          onClick={() =>
            set.mutate(
              { id: b.account.id, plan, book: plan === "enterprise" ? book.trim() : null },
              { onSuccess: (p) => toast({ title: "Plan changed", description: `${PLAN_LABEL[p.plan]} from ${formatTimestamp(p.effective_from)}.` }) },
            )
          }
        >
          Set plan
        </Button>
      </div>
    </div>
  );
}

function HoldForm({ b }: { b: AccountBilling }) {
  const hold = useSetDunningHold();
  const { toast } = useToast();
  const [days, setDays] = useState("14");
  const [reason, setReason] = useState("");
  const n = Number(days);
  const daysError = Number.isInteger(n) && n >= 1 && n <= 90 ? null : "1 to 90 days.";
  return (
    <div className="flex flex-col gap-3">
      <h3 className="text-[13px] font-medium">Hold dunning</h3>
      <p className="text-xs text-muted">No reminders or suspension until the hold ends; a billing suspension is lifted at once.</p>
      {hold.error ? <ErrorBanner error={hold.error} /> : null}
      <Field id="hold-days" label="Days" error={daysError}>
        <Input id="hold-days" type="number" min={1} max={90} value={days} onChange={(e) => setDays(e.target.value)} />
      </Field>
      <Field id="hold-reason" label="Reason">
        <Textarea id="hold-reason" rows={2} maxLength={500} value={reason} onChange={(e) => setReason(e.target.value)} />
      </Field>
      <div>
        <Button
          disabled={daysError !== null || reason.trim() === ""}
          loading={hold.isPending}
          onClick={() =>
            hold.mutate(
              { id: b.account.id, until: Date.now() + n * DAY_MS, reason: reason.trim() },
              { onSuccess: () => toast({ title: "Dunning held", description: `For ${n} days.` }) },
            )
          }
        >
          Hold
        </Button>
      </div>
    </div>
  );
}

function AccountPanel({ id }: { id: string }) {
  const account = useBillingAccount(id);
  if (account.error) return <ErrorBanner error={account.error} onRetry={() => void account.refetch()} />;
  const b = account.data;
  if (!b) return <Skeleton className="h-24 w-full" />;
  return (
    <div className="flex flex-col gap-5">
      <Facts
        items={[
          { label: "Plan", value: `${PLAN_LABEL[b.plan.plan]} (book ${b.plan.book}, since ${dayLabel(b.plan.effective_from)})` },
          { label: `Month to date (${cycleLabel(b.cycle_start)})`, value: formatMoney(b.month_to_date_micros, b.currency) },
          { label: "Credits left", value: formatMoney(b.credits_remaining_micros, b.currency) },
          { label: "Balance due", value: formatMoney(b.balance_due_micros, b.currency) },
          { label: "Payment method", value: b.profile.payment_method ?? "None" },
          ...(b.profile.dunning_hold_until ? [{ label: "Dunning held until", value: `${formatTimestamp(b.profile.dunning_hold_until)} - ${b.profile.dunning_hold_reason ?? ""}` }] : []),
          ...(b.profile.suspended_for ? [{ label: "Suspended by billing", value: b.profile.suspended_for.replace("_", " ") }] : []),
        ]}
      />
      <PlanForm key={`${b.plan.plan}:${b.plan.book}`} b={b} />
      <HoldForm b={b} />
    </div>
  );
}

export function BillingAccounts() {
  const accounts = useBillingAccounts();
  const { get, patch } = useUrlState();
  const open = get("account");
  const name = accounts.data?.find((l) => l.account.id === open)?.account.name;
  return (
    <>
      <DataTable
        aria-label="Billing accounts"
        columns={columns}
        rows={accounts.data}
        rowKey={(l) => l.account.id}
        error={accounts.error}
        onRetry={() => void accounts.refetch()}
        onRowClick={(l) => patch({ account: l.account.id }, "push")}
        defaultSort={{ id: "mtd", desc: true }}
        empty={<EmptyState kind="no-data" title="No accounts" />}
      />
      <SlideOver open={open !== null} onOpenChange={(o) => (o ? undefined : patch({ account: null }, "push"))} title={name ?? "Account billing"}>
        {open ? <AccountPanel id={open} /> : null}
      </SlideOver>
    </>
  );
}
