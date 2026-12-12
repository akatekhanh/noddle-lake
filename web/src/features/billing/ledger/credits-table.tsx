"use client";

import { DataTable, EmptyState, type Column } from "@/components/kit";
import type { Credit } from "@/lib/api/endpoints/billing-ledger";
import { CREDIT_KIND_LABEL, dayLabel, formatMoney } from "./money";

type Props = {
  credits: Credit[] | undefined;
  error: unknown;
  onRetry: () => void;
  currency?: string;
  /** Platform console: the account column. */
  accountName?: (id: string) => string;
};

/** Credits (trial, commitment, promotion, credit note): what is left of each and when it expires. */
export function CreditsTable({ credits, error, onRetry, currency = "usd", accountName }: Props) {
  const columns: Column<Credit>[] = [
    ...(accountName ? [{ id: "account", header: "Account", cell: (c: Credit) => accountName(c.account_id), sortValue: (c: Credit) => accountName(c.account_id) }] : []),
    {
      id: "reason",
      header: "Credit",
      flex: true,
      cell: (c) => (
        <div className="flex flex-col">
          <span>{c.reason}</span>
          <span className="text-xs text-muted">{CREDIT_KIND_LABEL[c.kind] ?? c.kind}</span>
        </div>
      ),
    },
    { id: "amount", header: "Amount", numeric: true, hideBelow: "sm", cell: (c) => formatMoney(c.amount_micros, currency), sortValue: (c) => c.amount_micros },
    { id: "left", header: "Left", numeric: true, cell: (c) => formatMoney(c.remaining_micros, currency), sortValue: (c) => c.remaining_micros },
    { id: "expires", header: "Expires", cell: (c) => dayLabel(c.expires_at), sortValue: (c) => c.expires_at },
  ];
  return (
    <DataTable
      aria-label="Credits"
      columns={columns}
      rows={credits}
      rowKey={(c) => c.id}
      error={error}
      onRetry={onRetry}
      defaultSort={{ id: "expires", desc: false }}
      empty={<EmptyState kind="no-data" title="No credits" description="Trial, promotion and commitment credits, and credit notes on paid invoices, appear here." />}
    />
  );
}
