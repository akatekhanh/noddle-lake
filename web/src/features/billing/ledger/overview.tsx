"use client";

import { CreditCard } from "lucide-react";
import { Button, Card, ErrorBanner, Skeleton, StatTile, StatusPill, useToast } from "@/components/kit";
import { Facts } from "@/features/platform/ops/facts";
import type { AccountBilling, BillingAlert } from "@/lib/api/endpoints/billing-ledger";
import { formatTimestamp } from "@/lib/format";
import { PLAN_LABEL, cycleLabel, dayLabel, formatMoney } from "./money";
import { useAccountBilling, usePaymentMethodSession, useSelectPlan } from "./queries";

// The account's billing at a glance (getAccountBilling): this cycle's rated
// amount, credits, what is due, the plan and the payment method.

const SEVERITY: Record<BillingAlert["severity"], { status: string; label: string }> = {
  info: { status: "ready", label: "Info" },
  warning: { status: "pending", label: "Warning" },
  critical: { status: "failed", label: "Action needed" },
};

function Tiles({ b }: { b: AccountBilling }) {
  return (
    <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4">
      <StatTile label={`Month to date (${cycleLabel(b.cycle_start)})`} value={formatMoney(b.month_to_date_micros, b.currency)} hint="Rated usage, before credits" />
      <StatTile label="Credits left" value={formatMoney(b.credits_remaining_micros, b.currency)} />
      <StatTile
        label="Balance due"
        value={formatMoney(b.balance_due_micros, b.currency)}
        hint={b.oldest_overdue_days ? `${b.oldest_overdue_days} days overdue` : undefined}
      />
      <StatTile label="Plan" value={PLAN_LABEL[b.plan.plan] ?? b.plan.plan} hint={b.trial_ends_at ? `Trial ends ${dayLabel(b.trial_ends_at)}` : undefined} />
    </div>
  );
}

function PaymentCard({ b }: { b: AccountBilling }) {
  const session = usePaymentMethodSession();
  const { toast } = useToast();
  const method = b.profile.payment_method;
  return (
    <Card
      title="Payment method"
      description="Cards and bank details are held by the payment provider; this console never sees them."
      actions={
        <Button
          icon={CreditCard}
          loading={session.isPending}
          onClick={() =>
            session.mutate(undefined, {
              onSuccess: (s) => {
                if (s.attached) {
                  toast({ title: "Payment method on file", description: s.attached });
                  return;
                }
                window.location.assign(s.url);
              },
              onError: (e) => toast({ title: "Could not open the payment page", description: e instanceof Error ? e.message : undefined, tone: "error" }),
            })
          }
        >
          {method ? "Change payment method" : "Add payment method"}
        </Button>
      }
    >
      <Facts
        items={[
          { label: "On file", value: method ?? "None" },
          ...(b.profile.payment_method_at ? [{ label: "Added", value: formatTimestamp(b.profile.payment_method_at) }] : []),
          { label: "Provider", value: b.provider === "fake" ? "Development (no real payments)" : b.provider },
        ]}
      />
    </Card>
  );
}

function PlanCard({ b }: { b: AccountBilling }) {
  const select = useSelectPlan();
  const { toast } = useToast();
  const onTrial = b.plan.plan === "trial";
  return (
    <Card
      title="Plan"
      description="Prices come from the plan's price book in force at each hour. Committed and enterprise plans are arranged with us."
      actions={
        onTrial ? (
          <Button
            variant="primary"
            disabled={!b.profile.payment_method}
            loading={select.isPending}
            onClick={() =>
              select.mutate("pay_as_you_go", {
                onSuccess: (p) => toast({ title: "Pay as you go from the next hour", description: `From ${formatTimestamp(p.effective_from)}.` }),
              })
            }
          >
            Switch to pay as you go
          </Button>
        ) : null
      }
    >
      {select.error ? <ErrorBanner error={select.error} /> : null}
      <Facts
        items={[
          { label: "Plan", value: PLAN_LABEL[b.plan.plan] ?? b.plan.plan },
          { label: "Since", value: formatTimestamp(b.plan.effective_from) },
          { label: "Price book", value: b.plan.book, mono: true },
          ...(onTrial && !b.profile.payment_method ? [{ label: "Next step", value: "Add a payment method, then switch to pay as you go." }] : []),
        ]}
      />
    </Card>
  );
}

function Alerts({ alerts }: { alerts: BillingAlert[] }) {
  if (alerts.length === 0) return null;
  return (
    <Card title="Billing alerts" description="Budgets, payments and the trial; newest first.">
      <ul className="flex flex-col gap-2">
        {alerts.map((a) => (
          <li key={a.id} className="flex flex-wrap items-start gap-2 text-[13px]">
            <StatusPill status={SEVERITY[a.severity].status} label={SEVERITY[a.severity].label} />
            <span className="min-w-0 flex-1 break-words">{a.message}</span>
            <span className="text-xs text-muted">{dayLabel(a.created_at)}</span>
          </li>
        ))}
      </ul>
    </Card>
  );
}

export function BillingOverview() {
  const billing = useAccountBilling();
  if (billing.error) return <ErrorBanner error={billing.error} onRetry={() => void billing.refetch()} />;
  const b = billing.data;
  if (!b) return <Skeleton className="h-24 w-full" />;
  return (
    <div className="flex flex-col gap-4">
      {b.profile.suspended_for ? (
        <Card title="This account is suspended" description="Billing suspended it; paying what is due, or picking a plan after a trial, reinstates it.">
          <p className="text-[13px]">{b.profile.suspended_for === "trial_ended" ? "The trial has ended." : "An invoice is more than 30 days overdue."}</p>
        </Card>
      ) : null}
      <Tiles b={b} />
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <PlanCard b={b} />
        <PaymentCard b={b} />
      </div>
      <Alerts alerts={b.alerts} />
    </div>
  );
}
