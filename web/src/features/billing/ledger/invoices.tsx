"use client";

import { DataTable, EmptyState, ErrorBanner, SlideOver, Skeleton, type Column } from "@/components/kit";
import { useAccountWorkspaces } from "@/features/account/queries";
import type { Invoice } from "@/lib/api/endpoints/billing-ledger";
import { useUrlState } from "@/lib/url-state";
import { InvoiceBody, InvoiceStatusPill } from "./invoice-body";
import { cycleLabel, dayLabel, formatMoney } from "./money";
import { useAccountInvoice, useAccountInvoices } from "./queries";

// The account's invoices: one per UTC month, a draft during its review
// window, then final. Detail opens in a slide-over (`invoice` in the URL).

export const invoiceColumns: Column<Invoice>[] = [
  {
    id: "number",
    header: "Invoice",
    flex: true,
    cell: (i) => (
      <div className="flex flex-col">
        <span className="font-mono text-xs">{i.number}</span>
        <span className="text-xs text-muted">{cycleLabel(i.period_start)}</span>
      </div>
    ),
    sortValue: (i) => i.period_start,
  },
  { id: "status", header: "Status", cell: (i) => <InvoiceStatusPill status={i.status} />, sortValue: (i) => i.status },
  { id: "total", header: "Total", numeric: true, cell: (i) => formatMoney(i.total_micros, i.currency), sortValue: (i) => i.total_micros },
  { id: "due", header: "Due", numeric: true, hideBelow: "sm", cell: (i) => formatMoney(i.amount_due_micros, i.currency), sortValue: (i) => i.amount_due_micros },
  { id: "due_at", header: "Due date", hideBelow: "md", cell: (i) => dayLabel(i.due_at), sortValue: (i) => i.due_at ?? 0 },
];

function AccountInvoicePanel({ id, onClose }: { id: string | null; onClose: () => void }) {
  const invoice = useAccountInvoice(id);
  const workspaces = useAccountWorkspaces();
  const names = new Map((workspaces.data ?? []).map((w) => [w.id, w.name]));
  return (
    <SlideOver open={id !== null} onOpenChange={(open) => (open ? undefined : onClose())} title={invoice.data?.number ?? "Invoice"} expandable>
      {invoice.error ? <ErrorBanner error={invoice.error} onRetry={() => void invoice.refetch()} /> : null}
      {invoice.data ? <InvoiceBody invoice={invoice.data} workspaceName={(w) => names.get(w) ?? w} /> : <Skeleton className="h-24 w-full" />}
    </SlideOver>
  );
}

export function AccountInvoices() {
  const invoices = useAccountInvoices();
  const { get, patch } = useUrlState();
  const open = get("invoice");
  return (
    <>
      <DataTable
        aria-label="Invoices"
        columns={invoiceColumns}
        rows={invoices.data}
        rowKey={(i) => i.id}
        error={invoices.error}
        onRetry={() => void invoices.refetch()}
        onRowClick={(i) => patch({ invoice: i.id }, "push")}
        defaultSort={{ id: "number", desc: true }}
        empty={<EmptyState kind="no-data" title="No invoices yet" description="An invoice is drafted a few hours after each UTC month ends, reviewed for a few days, then finalized." />}
      />
      <AccountInvoicePanel id={open} onClose={() => patch({ invoice: null }, "push")} />
    </>
  );
}
