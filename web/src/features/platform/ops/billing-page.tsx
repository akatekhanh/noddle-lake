"use client";

import { RefreshCw, Receipt } from "lucide-react";
import { Button, Card, PageBody, PageHeader, useToast, type SelectOption } from "@/components/kit";
import { UsageView, useUsageQuery } from "@/features/billing/usage-view";
import { useAccounts } from "../queries";
import { usePlatformUsage, useRunRollup } from "../ops-queries";

const GROUPS: SelectOption[] = [
  { value: "account", label: "By account" },
  { value: "day", label: "By day" },
  { value: "product", label: "By product" },
  { value: "meter", label: "By meter only" },
];

/**
 * /platform/billing: usage across accounts (M1 metering). ADR-034 (billing
 * stack) is open, so plans, price books, invoices and dunning are not built.
 */
export function PlatformBillingPage() {
  const { query, by, days } = useUsageQuery(GROUPS);
  const usage = usePlatformUsage(query);
  const accounts = useAccounts(null);
  const rollup = useRunRollup();
  const { toast } = useToast();
  const names = new Map((accounts.data ?? []).map((a) => [a.id, a.name]));
  return (
    <PageBody>
      <PageHeader
        title="Billing"
        icon={Receipt}
        description="Usage across every account, rolled up hourly into the usage ledger. Each account sees its own in its Billing area and in system.billing.usage."
        actions={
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
        }
      />
      <div className="flex flex-col gap-4">
        <UsageView
          title="Usage"
          description="Quantities per meter. NU are normalized units: interim factors by size, engine and placement until price books exist."
          groups={GROUPS}
          by={by}
          days={days}
          summary={usage.data}
          error={usage.error}
          onRetry={() => void usage.refetch()}
          nameOf={(_, id) => names.get(id) ?? id}
        />
        <Card title="Plans, price books and invoices" description="Coming with ADR-034 (billing stack). Until it is decided, the platform meters usage only: no prices, invoices, credits or payments." >
          <p className="text-[13px] text-muted">The ledger keeps raw keys (size, engine, placement, tokens, bytes) on every record, so usage can be rated once price books exist.</p>
        </Card>
      </div>
    </PageBody>
  );
}
