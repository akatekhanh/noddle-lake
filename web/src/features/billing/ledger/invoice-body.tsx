"use client";

import { DataTable, EmptyState, StatusPill, type Column } from "@/components/kit";
import { Facts } from "@/features/platform/ops/facts";
import type { Invoice, InvoiceDetail, InvoiceLine } from "@/lib/api/endpoints/billing-ledger";
import { formatTimestamp } from "@/lib/format";
import { METER_LABEL, formatQuantity } from "../usage-view";
import { INVOICE_STATUS_LABEL, INVOICE_STATUS_PILL, cycleLabel, dayLabel, formatMoney } from "./money";

// One invoice as both consoles show it: totals, lines per meter, product
// and workspace, and its credit notes. A finalized invoice never changes;
// corrections are the credit notes listed under it.

export function InvoiceStatusPill({ status }: { status: Invoice["status"] }) {
  return <StatusPill status={INVOICE_STATUS_PILL[status]} label={INVOICE_STATUS_LABEL[status]} />;
}

const LINE_KIND: Record<InvoiceLine["kind"], string> = {
  usage: "Usage",
  fee: "Fee",
  commitment_shortfall: "Commitment shortfall",
  credit: "Credit",
  adjustment: "Adjustment",
};

function lineColumns(currency: string, workspaceName: (id: string) => string): Column<InvoiceLine>[] {
  return [
    {
      id: "item",
      header: "Item",
      flex: true,
      cell: (l) => (
        <div className="flex flex-col">
          <span>{l.meter ? (METER_LABEL[l.meter] ?? l.meter) : l.description}</span>
          <span className="text-xs text-muted">
            {[LINE_KIND[l.kind], l.product, l.workspace_id ? workspaceName(l.workspace_id) : null].filter(Boolean).join(" - ")}
          </span>
        </div>
      ),
    },
    { id: "quantity", header: "Quantity", numeric: true, hideBelow: "sm", cell: (l) => (l.unit ? formatQuantity(l.quantity, l.unit) : "-") },
    { id: "amount", header: "Amount", numeric: true, cell: (l) => formatMoney(l.amount_micros, currency), sortValue: (l) => l.amount_micros },
  ];
}

export function InvoiceSummary({ invoice }: { invoice: Invoice }) {
  const c = invoice.currency;
  return (
    <Facts
      items={[
        { label: "Status", value: <InvoiceStatusPill status={invoice.status} /> },
        { label: "Period", value: `${cycleLabel(invoice.period_start)} (${dayLabel(invoice.period_start)} to ${dayLabel(invoice.period_end - 1)})` },
        { label: "Subtotal", value: formatMoney(invoice.subtotal_micros, c) },
        { label: "Credits applied", value: formatMoney(-invoice.credits_micros, c) },
        ...(invoice.adjustments_micros !== 0 ? [{ label: "Adjustments", value: formatMoney(invoice.adjustments_micros, c) }] : []),
        { label: "Total", value: formatMoney(invoice.total_micros, c) },
        ...(invoice.credited_micros > 0 ? [{ label: "Credited", value: formatMoney(-invoice.credited_micros, c) }] : []),
        { label: "Amount due", value: formatMoney(invoice.amount_due_micros, c) },
        invoice.finalized_at
          ? { label: "Finalized", value: formatTimestamp(invoice.finalized_at) }
          : { label: "Review ends", value: formatTimestamp(invoice.review_ends_at) },
        ...(invoice.due_at ? [{ label: "Due", value: dayLabel(invoice.due_at) }] : []),
        ...(invoice.paid_at ? [{ label: "Paid", value: formatTimestamp(invoice.paid_at) }] : []),
      ]}
    />
  );
}

export function InvoiceBody({ invoice, workspaceName = (id) => id }: { invoice: InvoiceDetail; workspaceName?: (id: string) => string }) {
  return (
    <div className="flex flex-col gap-4">
      <InvoiceSummary invoice={invoice} />
      {invoice.provider_url ? (
        <p className="text-[13px]">
          <a className="underline underline-offset-2" href={invoice.provider_url} target="_blank" rel="noreferrer">
            Open the invoice at the payment provider
          </a>
        </p>
      ) : null}
      <DataTable
        aria-label="Invoice lines"
        columns={lineColumns(invoice.currency, workspaceName)}
        rows={invoice.lines}
        rowKey={(l) => l.id}
        empty={<EmptyState kind="no-data" compact title="No lines" />}
      />
      {invoice.credit_notes.length > 0 ? (
        <div className="flex flex-col gap-2">
          <h3 className="text-[13px] font-medium">Credit notes</h3>
          <Facts
            items={invoice.credit_notes.map((n) => ({
              label: n.number,
              value: `${formatMoney(n.amount_micros, invoice.currency)} - ${n.reason} (${dayLabel(n.created_at)})`,
            }))}
          />
        </div>
      ) : null}
    </div>
  );
}
