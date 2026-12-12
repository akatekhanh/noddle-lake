"use client";

import { Card, Chip, ErrorBanner, Skeleton } from "@/components/kit";
import { AccountStatusPill } from "@/features/tenancy/account-status";
import { MODE_LABEL, modeText, quotaRows } from "@/features/tenancy/labels";
import { QuotaUsage } from "@/features/tenancy/quota-usage";
import { useAccountSummary } from "../queries";

/**
 * The calling account for its admins (getAccountSummary): mode, status and
 * usage against each quota. Quotas are set by the platform; past one,
 * createWorkspace is refused with RESOURCE_EXHAUSTED.
 */
export function AccountOverviewCard() {
  const summary = useAccountSummary();
  const account = summary.data;
  const title = account ? (account.display_name ?? account.name) : "Account";
  return (
    <Card
      title={title}
      description={account ? <span className="font-mono">{account.name}</span> : undefined}
      actions={
        account ? (
          <div className="flex items-center gap-2">
            <Chip tone="outline">{MODE_LABEL[account.deployment_mode]}</Chip>
            <AccountStatusPill status={account.status} />
          </div>
        ) : null
      }
    >
      {summary.isPending ? (
        <Skeleton className="h-10 w-full" />
      ) : summary.error ? (
        <ErrorBanner error={summary.error} onRetry={() => void summary.refetch()} />
      ) : account ? (
        <div className="flex flex-col gap-3">
          <p className="text-xs text-muted">
            {modeText(account.deployment_mode)}
            {account.region ? ` Region ${account.region}.` : ""}
          </p>
          <QuotaUsage rows={quotaRows(account)} />
          <p className="text-[11px] text-muted">Quotas are set by the platform team; ask them to raise one.</p>
        </div>
      ) : null}
    </Card>
  );
}
