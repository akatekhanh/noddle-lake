"use client";

import { DataTable, EmptyState, type Column } from "@/components/kit";
import { InvoiceStatusPill } from "@/features/billing/ledger/invoice-body";
import { dayLabel, formatMoney } from "@/features/billing/ledger/money";
import type { DunningEntry } from "@/lib/api/endpoints/billing-ledger";
import { useDunningQueue } from "./queries";

// Unpaid invoices past due: reminders at 1, 7 and 14 days, suspension at 30
// unless a hold runs (Accounts tab). Paying reinstates the account.

export function DunningQueue({ accountName }: { accountName: (id: string) => string }) {
  const queue = useDunningQueue();
  const columns: Column<DunningEntry>[] = [
    {
      id: "account",
      header: "Account",
      flex: true,
      cell: (e) => (
        <div className="flex flex-col">
          <span>{accountName(e.invoice.account_id)}</span>
          <span className="font-mono text-xs text-muted">{e.invoice.number}</span>
        </div>
      ),
      flags: (e) => [...(e.hold_until ? [`held to ${dayLabel(e.hold_until)}`] : []), ...(e.suspended_for ? ["suspended"] : [])],
    },
    { id: "status", header: "Status", hideBelow: "sm", cell: (e) => <InvoiceStatusPill status={e.invoice.status} /> },
    { id: "due", header: "Due", numeric: true, cell: (e) => formatMoney(e.invoice.amount_due_micros, e.invoice.currency), sortValue: (e) => e.invoice.amount_due_micros },
    { id: "late", header: "Days late", numeric: true, cell: (e) => String(e.days_overdue), sortValue: (e) => e.days_overdue },
  ];
  return (
    <DataTable
      aria-label="Dunning queue"
      columns={columns}
      rows={queue.data}
      rowKey={(e) => e.invoice.id}
      error={queue.error}
      onRetry={() => void queue.refetch()}
      defaultSort={{ id: "late", desc: true }}
      empty={<EmptyState kind="no-data" title="Nothing overdue" />}
    />
  );
}
