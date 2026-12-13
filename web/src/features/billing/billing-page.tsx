"use client";

import { Receipt } from "lucide-react";
import { PageBody, PageHeader, TabPanel, Tabs, type SelectOption } from "@/components/kit";
import { useAccountWorkspaces } from "@/features/account/queries";
import { useUrlState } from "@/lib/url-state";
import { ClosureCard } from "./closure-card";
import { Budgets } from "./ledger/budgets";
import { CreditsTable } from "./ledger/credits-table";
import { AccountInvoices } from "./ledger/invoices";
import { BillingOverview } from "./ledger/overview";
import { useAccountBilling, useAccountCredits } from "./ledger/queries";
import { useAccountUsage } from "./queries";
import { suspendedFor } from "./suspension";
import { SupportApprovals } from "./support-approvals";
import { UsageView, useUsageQuery } from "./usage-view";

const GROUPS: SelectOption[] = [
  { value: "day", label: "By day" },
  { value: "product", label: "By product" },
  { value: "workspace", label: "By workspace" },
  { value: "compute", label: "By compute" },
];

const TABS = [
  { value: "overview", label: "Overview" },
  { value: "invoices", label: "Invoices" },
  { value: "credits", label: "Credits" },
  { value: "budgets", label: "Budgets" },
  { value: "usage", label: "Usage" },
  { value: "support", label: "Support access" },
  { value: "account", label: "Account" },
];

/** What an account suspended for billing or at trial end can still call (x-while-suspended). */
const WHILE_SUSPENDED = new Set(["overview", "invoices", "credits"]);

/**
 * /account/billing (ADR-034): the plan, this cycle's rated amount, invoices,
 * credits, budgets and the payment method; metered usage; support-access
 * approvals and closure. While billing suspends the account, only the plan,
 * payment method, invoices and credits.
 */
export function BillingPage() {
  const { get, patch } = useUrlState();
  const billing = useAccountBilling();
  const suspended = suspendedFor(billing.data) !== null;
  const tabs = suspended ? TABS.filter((t) => WHILE_SUSPENDED.has(t.value)) : TABS;
  const tab = tabs.some((t) => t.value === get("tab")) ? get("tab")! : "overview";
  return (
    <PageBody>
      <PageHeader
        title="Billing"
        icon={Receipt}
        description="Your plan, invoices, credits and budgets, and what this account used. Usage is rated hourly with the price book in force at each hour; the raw records are in system.billing.usage."
      />
      <Tabs
        aria-label="Billing views"
        value={tab}
        onValueChange={(next) => patch({ tab: next === "overview" ? null : next, by: null, invoice: null }, "push")}
        items={tabs}
      >
        <TabPanel value="overview">{tab === "overview" ? <BillingOverview /> : null}</TabPanel>
        <TabPanel value="invoices">{tab === "invoices" ? <AccountInvoices /> : null}</TabPanel>
        <TabPanel value="credits">{tab === "credits" ? <AccountCredits /> : null}</TabPanel>
        {suspended ? null : (
          <>
            <TabPanel value="budgets">{tab === "budgets" ? <AccountBudgets /> : null}</TabPanel>
            <TabPanel value="usage">{tab === "usage" ? <AccountUsage /> : null}</TabPanel>
            <TabPanel value="support">
              <SupportApprovals />
            </TabPanel>
            <TabPanel value="account">
              <ClosureCard />
            </TabPanel>
          </>
        )}
      </Tabs>
    </PageBody>
  );
}

function AccountCredits() {
  const credits = useAccountCredits();
  const billing = useAccountBilling();
  return <CreditsTable credits={credits.data} error={credits.error} onRetry={() => void credits.refetch()} currency={billing.data?.currency} />;
}

function AccountBudgets() {
  const billing = useAccountBilling();
  return <Budgets currency={billing.data?.currency} />;
}

function AccountUsage() {
  const { query, by, days } = useUsageQuery(GROUPS);
  const usage = useAccountUsage(query);
  const workspaces = useAccountWorkspaces();
  const names = new Map((workspaces.data ?? []).map((w) => [w.id, w.name]));
  return (
    <UsageView
      title="Usage"
      description="Quantities per meter. NU are normalized units by size and engine; the Overview and Invoices show them priced."
      groups={GROUPS}
      by={by}
      days={days}
      summary={usage.data}
      error={usage.error}
      onRetry={() => void usage.refetch()}
      nameOf={(_, id) => names.get(id) ?? id}
    />
  );
}
