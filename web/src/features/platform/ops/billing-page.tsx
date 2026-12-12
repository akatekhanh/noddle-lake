"use client";

import { Play, RefreshCw, Receipt } from "lucide-react";
import { useState } from "react";
import { Button, Card, DataTable, EmptyState, PageBody, PageHeader, TabPanel, Tabs, useToast, type Column, type SelectOption } from "@/components/kit";
import { formatMoney } from "@/features/billing/ledger/money";
import { METER_LABEL, UsageView, formatQuantity, useUsageQuery } from "@/features/billing/usage-view";
import type { RatedRow } from "@/lib/api/endpoints/billing-ledger";
import { useUrlState } from "@/lib/url-state";
import { useAccounts } from "../queries";
import { usePlatformUsage, useRunRollup } from "../ops-queries";
import { BillingAccounts } from "./billing/accounts";
import { PlatformCredits } from "./billing/credits";
import { DunningQueue } from "./billing/dunning";
import { PlatformInvoices } from "./billing/invoices";
import { PriceBooks } from "./billing/price-books";
import { useRatedUsage, useRunBillingCycle } from "./billing/queries";

const GROUPS: SelectOption[] = [
  { value: "account", label: "By account" },
  { value: "day", label: "By day" },
  { value: "product", label: "By product" },
  { value: "meter", label: "By meter only" },
];

const TABS = [
  { value: "accounts", label: "Accounts" },
  { value: "invoices", label: "Invoices" },
  { value: "prices", label: "Price books" },
  { value: "credits", label: "Credits" },
  { value: "dunning", label: "Dunning" },
  { value: "usage", label: "Usage" },
];

const DAY_MS = 86_400_000;

/**
 * /platform/billing (ADR-034): accounts with their plan and balance,
 * invoices, versioned price books, credits, the dunning queue, and usage
 * (metered quantities and rated amounts).
 */
export function PlatformBillingPage() {
  const { get, patch } = useUrlState();
  const tab = TABS.some((t) => t.value === get("tab")) ? get("tab")! : "accounts";
  const accounts = useAccounts(null);
  const names = new Map((accounts.data ?? []).map((a) => [a.id, a.name]));
  const nameOf = (id: string) => names.get(id) ?? id;
  return (
    <PageBody>
      <PageHeader
        title="Billing"
        icon={Receipt}
        description="Usage is rated hourly with the price book in force at each hour, invoiced per UTC month, and collected through the payment provider."
        actions={<RunCycleButton />}
      />
      <Tabs
        aria-label="Billing views"
        value={tab}
        onValueChange={(next) => patch({ tab: next === "accounts" ? null : next, by: null, account: null, invoice: null, version: null, status: null }, "push")}
        items={TABS}
      >
        <TabPanel value="accounts">{tab === "accounts" ? <BillingAccounts /> : null}</TabPanel>
        <TabPanel value="invoices">{tab === "invoices" ? <PlatformInvoices accountName={nameOf} /> : null}</TabPanel>
        <TabPanel value="prices">{tab === "prices" ? <PriceBooks /> : null}</TabPanel>
        <TabPanel value="credits">{tab === "credits" ? <PlatformCredits accounts={accounts.data ?? []} /> : null}</TabPanel>
        <TabPanel value="dunning">{tab === "dunning" ? <DunningQueue accountName={nameOf} /> : null}</TabPanel>
        <TabPanel value="usage">{tab === "usage" ? <PlatformUsage nameOf={nameOf} /> : null}</TabPanel>
      </Tabs>
    </PageBody>
  );
}

function RunCycleButton() {
  const run = useRunBillingCycle();
  const { toast } = useToast();
  return (
    <Button
      icon={Play}
      loading={run.isPending}
      onClick={() =>
        run.mutate(undefined, {
          onSuccess: (r) =>
            toast({
              title: r.errors.length ? "Billing pass finished with errors" : "Billing pass done",
              description: `${r.rated} lines rated, ${r.drafted} drafted, ${r.finalized} finalized, ${r.suspended} suspended.${r.errors.length ? ` ${r.errors.join("; ")}` : ""}`,
              tone: r.errors.length ? "error" : undefined,
            }),
          onError: (e) => toast({ title: "Billing pass failed", description: e instanceof Error ? e.message : undefined, tone: "error" }),
        })
      }
    >
      Run billing now
    </Button>
  );
}

const ratedColumns: Column<RatedRow>[] = [
  { id: "meter", header: "Meter", flex: true, cell: (r) => (r.meter ? (METER_LABEL[r.meter] ?? r.meter) : "-"), sortValue: (r) => r.meter ?? "" },
  { id: "quantity", header: "Quantity", numeric: true, hideBelow: "sm", cell: (r) => (r.unit ? formatQuantity(r.quantity, r.unit) : "-"), sortValue: (r) => r.quantity },
  { id: "amount", header: "Rated", numeric: true, cell: (r) => formatMoney(r.amount_micros), sortValue: (r) => r.amount_micros },
];

function RatedCard() {
  const [end] = useState(() => Math.ceil(Date.now() / DAY_MS) * DAY_MS);
  const rated = useRatedUsage({ start_time: end - 30 * DAY_MS, end_time: end, group_by: ["meter"] });
  return (
    <Card flush title="Rated, last 30 days" description={rated.data ? `Total ${formatMoney(rated.data.total_micros)} before credits.` : "Amounts per meter before credits."}>
      <DataTable
        aria-label="Rated usage"
        columns={ratedColumns}
        rows={rated.data?.rows}
        rowKey={(r) => r.meter ?? "-"}
        error={rated.error}
        onRetry={() => void rated.refetch()}
        defaultSort={{ id: "amount", desc: true }}
        empty={<EmptyState kind="no-data" title="Nothing rated in this window" />}
      />
    </Card>
  );
}

function PlatformUsage({ nameOf }: { nameOf: (id: string) => string }) {
  const { query, by, days } = useUsageQuery(GROUPS);
  const usage = usePlatformUsage(query);
  const rollup = useRunRollup();
  const { toast } = useToast();
  return (
    <div className="flex flex-col gap-4">
      <div className="flex justify-end">
        <Button
          icon={RefreshCw}
          loading={rollup.isPending}
          onClick={() =>
            rollup.mutate(undefined, {
              onSuccess: (r) => toast({ title: "Usage rolled up", description: `${r.records} new records.` }),
              onError: (e) => toast({ title: "Rollup failed", description: e instanceof Error ? e.message : undefined, tone: "error" }),
            })
          }
        >
          Roll up now
        </Button>
      </div>
      <RatedCard />
      <UsageView
        title="Usage"
        description="Quantities per meter from the usage ledger. NU are normalized units by size, engine and placement."
        groups={GROUPS}
        by={by}
        days={days}
        summary={usage.data}
        error={usage.error}
        onRetry={() => void usage.refetch()}
        nameOf={(_, id) => nameOf(id)}
      />
    </div>
  );
}
