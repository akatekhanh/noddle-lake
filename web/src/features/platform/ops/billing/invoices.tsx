"use client";

import { useState } from "react";
import { Button, DataTable, Dialog, EmptyState, ErrorBanner, Field, Input, Select, SlideOver, Skeleton, Textarea, Toolbar, useToast, type Column } from "@/components/kit";
import { InvoiceBody } from "@/features/billing/ledger/invoice-body";
import { invoiceColumns } from "@/features/billing/ledger/invoices";
import { INVOICE_STATUS_LABEL, formatMoney, parseMoney } from "@/features/billing/ledger/money";
import type { Invoice, InvoiceDetail, InvoiceStatus } from "@/lib/api/endpoints/billing-ledger";
import { useUrlState } from "@/lib/url-state";
import { useInvoice, useInvoiceAction, useInvoices, type InvoiceAction } from "./queries";

// Invoices across accounts. A draft can be adjusted or finalized early; a
// finalized invoice is never edited - it takes credit notes, or is marked
// paid when the money came outside the provider.

const STATUSES = [{ value: "all", label: "Every status" }, ...Object.entries(INVOICE_STATUS_LABEL).map(([value, label]) => ({ value, label }))];

type AmountKind = "adjust" | "credit-note";

function AmountDialog({ invoice, kind, onClose }: { invoice: InvoiceDetail; kind: AmountKind; onClose: () => void }) {
  const act = useInvoiceAction();
  const { toast } = useToast();
  const [amount, setAmount] = useState("");
  const [text, setText] = useState("");
  const micros = parseMoney(amount);
  const room = invoice.total_micros - invoice.credited_micros;
  const valid = micros !== null && micros !== 0 && (kind === "adjust" || (micros > 0 && micros <= room));
  const hint =
    kind === "adjust"
      ? "Signed, to the cent: negative lowers the draft's total."
      : `Positive, at most ${formatMoney(room, invoice.currency)}. On a paid invoice it becomes an account credit.`;
  return (
    <Dialog
      open
      onOpenChange={(o) => (o ? undefined : onClose())}
      title={kind === "adjust" ? "Adjust draft" : "Issue credit note"}
      description={invoice.number}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button
            variant="primary"
            disabled={!valid || text.trim() === ""}
            loading={act.isPending}
            onClick={() =>
              act.mutate(
                { id: invoice.id, action: { kind, amount_micros: micros!, text: text.trim() } },
                {
                  onSuccess: () => {
                    toast({ title: kind === "adjust" ? "Adjustment added" : "Credit note issued" });
                    onClose();
                  },
                },
              )
            }
          >
            {kind === "adjust" ? "Add adjustment" : "Issue"}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        {act.error ? <ErrorBanner error={act.error} /> : null}
        <Field id="inv-amount" label="Amount" hint={hint}>
          <Input id="inv-amount" inputMode="decimal" value={amount} onChange={(e) => setAmount(e.target.value)} />
        </Field>
        <Field id="inv-text" label={kind === "adjust" ? "Description" : "Reason"} hint="Shown on the invoice.">
          <Textarea id="inv-text" rows={2} maxLength={500} value={text} onChange={(e) => setText(e.target.value)} />
        </Field>
      </div>
    </Dialog>
  );
}

function InvoiceActions({ invoice, onAmount }: { invoice: InvoiceDetail; onAmount: (kind: AmountKind) => void }) {
  const act = useInvoiceAction();
  const { toast } = useToast();
  const run = (action: InvoiceAction, done: string) =>
    act.mutate({ id: invoice.id, action }, { onSuccess: () => toast({ title: done }), onError: (e) => toast({ title: "Not done", description: e instanceof Error ? e.message : undefined, tone: "error" }) });
  if (invoice.status === "draft") {
    return (
      <>
        <Button size="sm" onClick={() => onAmount("adjust")}>
          Adjust
        </Button>
        <Button size="sm" variant="primary" loading={act.isPending} onClick={() => run({ kind: "finalize" }, "Invoice finalized")}>
          Finalize now
        </Button>
      </>
    );
  }
  return (
    <>
      <Button size="sm" onClick={() => onAmount("credit-note")} disabled={invoice.total_micros <= invoice.credited_micros}>
        Credit note
      </Button>
      {invoice.status !== "paid" ? (
        <Button size="sm" loading={act.isPending} onClick={() => run({ kind: "mark-paid" }, "Marked paid")}>
          Mark paid
        </Button>
      ) : null}
    </>
  );
}

function InvoicePanel({ id, onClose }: { id: string | null; onClose: () => void }) {
  const invoice = useInvoice(id);
  const [amount, setAmount] = useState<AmountKind | null>(null);
  const data = invoice.data;
  return (
    <SlideOver
      open={id !== null}
      onOpenChange={(o) => (o ? undefined : onClose())}
      title={data?.number ?? "Invoice"}
      expandable
      actions={data ? <InvoiceActions invoice={data} onAmount={setAmount} /> : null}
    >
      {invoice.error ? <ErrorBanner error={invoice.error} onRetry={() => void invoice.refetch()} /> : null}
      {data ? <InvoiceBody invoice={data} /> : <Skeleton className="h-24 w-full" />}
      {data && amount ? <AmountDialog invoice={data} kind={amount} onClose={() => setAmount(null)} /> : null}
    </SlideOver>
  );
}

export function PlatformInvoices({ accountName }: { accountName: (id: string) => string }) {
  const { get, patch } = useUrlState();
  const status = STATUSES.some((s) => s.value === get("status")) && get("status") !== "all" ? (get("status") as InvoiceStatus) : null;
  const invoices = useInvoices(null, status);
  const columns: Column<Invoice>[] = [
    { id: "account", header: "Account", cell: (i) => accountName(i.account_id), sortValue: (i) => accountName(i.account_id) },
    ...invoiceColumns.filter((c) => c.id !== "due_at"),
  ];
  return (
    <div className="flex flex-col gap-3">
      <Toolbar>
        <div className="w-48">
          <Select aria-label="Status" value={status ?? "all"} onValueChange={(v) => patch({ status: v === "all" ? null : v })} options={STATUSES} />
        </div>
      </Toolbar>
      <DataTable
        aria-label="Invoices"
        columns={columns}
        rows={invoices.data}
        rowKey={(i) => i.id}
        error={invoices.error}
        onRetry={() => void invoices.refetch()}
        onRowClick={(i) => patch({ invoice: i.id }, "push")}
        defaultSort={{ id: "number", desc: true }}
        empty={<EmptyState kind="no-data" title="No invoices" description="Drafts appear a few hours after each UTC month ends." />}
      />
      <InvoicePanel id={get("invoice")} onClose={() => patch({ invoice: null }, "push")} />
    </div>
  );
}
