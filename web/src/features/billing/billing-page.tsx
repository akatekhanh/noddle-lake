"use client";

import { Receipt } from "lucide-react";
import { PageBody, PageHeader, TabPanel, Tabs, type SelectOption } from "@/components/kit";
import { useAccountWorkspaces } from "@/features/account/queries";
import { useUrlState } from "@/lib/url-state";
import { ClosureCard } from "./closure-card";
import { useAccountUsage } from "./queries";
import { SupportApprovals } from "./support-approvals";
import { UsageView, useUsageQuery } from "./usage-view";

const GROUPS: SelectOption[] = [
  { value: "day", label: "By day" },
  { value: "product", label: "By product" },
  { value: "workspace", label: "By workspace" },
  { value: "compute", label: "By compute" },
];

const TABS = [
  { value: "usage", label: "Usage" },
  { value: "support", label: "Support access" },
  { value: "account", label: "Account" },
];

/**
 * /account/billing: the account's usage (metering only - plans, invoices
 * and payment come with ADR-034), support-access approvals and closure.
 */
export function BillingPage() {
  const { get, patch } = useUrlState();
  const tab = TABS.some((t) => t.value === get("tab")) ? get("tab")! : "usage";
  return (
    <PageBody>
      <PageHeader
        title="Billing"
        icon={Receipt}
        description="What this account used, by day, product, workspace and compute. Plans, invoices and payment are not available yet; the same records are in system.billing.usage."
      />
      <Tabs aria-label="Billing views" value={tab} onValueChange={(next) => patch({ tab: next === "usage" ? null : next, by: null }, "push")} items={TABS}>
        <TabPanel value="usage">{tab === "usage" ? <AccountUsage /> : null}</TabPanel>
        <TabPanel value="support">
          <SupportApprovals />
        </TabPanel>
        <TabPanel value="account">
          <ClosureCard />
        </TabPanel>
      </Tabs>
    </PageBody>
  );
}

function AccountUsage() {
  const { query, by, days } = useUsageQuery(GROUPS);
  const usage = useAccountUsage(query);
  const workspaces = useAccountWorkspaces();
  const names = new Map((workspaces.data ?? []).map((w) => [w.id, w.name]));
  return (
    <UsageView
      title="Usage"
      description="Quantities per meter. NU are normalized units: interim factors by size and engine until price books exist."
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
