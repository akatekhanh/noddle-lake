"use client";

import { useState, type ReactNode } from "react";
import { Button, Card, ErrorBanner, SlideOver } from "@/components/kit";
import { AccountStatusPill } from "@/features/tenancy/account-status";
import { MODE_LABEL, quotaRows } from "@/features/tenancy/labels";
import { engineLabel } from "@/features/tenancy/engines-field";
import { DEFAULT_PRODUCTS, productLabel } from "@/features/tenancy/products-field";
import { QuotaUsage } from "@/features/tenancy/quota-usage";
import { formatCount, formatRelative, formatTimestamp } from "@/lib/format";
import type { Account } from "@/lib/api/types";
import { CopyValue } from "@/features/compute/detail/copy-block";
import { accountConsoleUrl, currentWhere } from "./account-console-url";
import { AccountSettingsForm } from "./account-settings-form";
import { AccountStatusDialog } from "./account-status-dialog";
import { AccountOpsCards } from "./ops/account-ops-cards";
import { useAccount } from "./queries";

type Props = { id: string | null; initial: Account | undefined; onClose: () => void };

/**
 * One account as the platform sees it (getAccount): the record, usage
 * against quotas, settings, suspend / reactivate and, for byoc, its
 * deployment's release and last contact. Nothing inside the account.
 */
export function AccountSlideOver({ id, initial, onClose }: Props) {
  const account = useAccount(id);
  const data = account.data ?? initial;
  const [statusOpen, setStatusOpen] = useState(false);
  const suspended = data?.status === "suspended";
  return (
    <SlideOver
      open={id !== null}
      onOpenChange={(open) => (open ? undefined : onClose())}
      title={data?.name ?? "Account"}
      subtitle={data?.display_name ?? undefined}
      actions={
        data && data.status !== ("closing" as string) && data.status !== ("deleted" as string) ? (
          <Button size="sm" variant={suspended ? "primary" : "destructive"} onClick={() => setStatusOpen(true)}>
            {suspended ? "Reactivate" : "Suspend"}
          </Button>
        ) : null
      }
    >
      {account.error && !data ? <ErrorBanner error={account.error} onRetry={() => void account.refetch()} /> : null}
      {data ? (
        <div className="flex flex-col gap-4">
          <AccountRecord account={data} />
          <ConsoleCard account={data} />
          <Card title="Usage and quotas" description="Only a platform admin changes a quota; past either one, createWorkspace is refused.">
            <QuotaUsage rows={quotaRows(data)} />
          </Card>
          <AccountOpsCards account={data} />
          <AccountSettingsForm key={`${data.id}:${JSON.stringify(data.quotas)}:${data.display_name}`} account={data} />
          {data.deployment_mode === "byoc" ? <DeploymentCard account={data} now={account.dataUpdatedAt} /> : null}
          <p className="text-xs text-muted">
            The platform console shows accounts as records only - never an account&apos;s catalogs, data, identities, jobs or audit events.
          </p>
          <AccountStatusDialog account={data} open={statusOpen} onOpenChange={setStatusOpen} />
        </div>
      ) : null}
    </SlideOver>
  );
}

function Facts({ items }: { items: { label: string; value: ReactNode; mono?: boolean }[] }) {
  return (
    <dl className="grid grid-cols-1 gap-x-6 gap-y-2.5 sm:grid-cols-[max-content_1fr]">
      {items.map((item) => (
        <div key={item.label} className="contents">
          <dt className="text-xs text-muted">{item.label}</dt>
          <dd className={item.mono ? "font-mono text-xs break-all text-foreground" : "text-[13px] break-words text-foreground"}>{item.value ?? "-"}</dd>
        </div>
      ))}
    </dl>
  );
}

function AccountRecord({ account }: { account: Account }) {
  return (
    <Card title="Record">
      <Facts
        items={[
          { label: "Name", value: account.name, mono: true },
          { label: "Display name", value: account.display_name ?? "-" },
          { label: "Status", value: <AccountStatusPill status={account.status} /> },
          { label: "Deployment mode", value: MODE_LABEL[account.deployment_mode] },
          { label: "Products", value: (account.products?.length ? account.products : DEFAULT_PRODUCTS).map(productLabel).join(", ") },
          { label: "Engines", value: ["duckdb", ...(account.engines ?? [])].map(engineLabel).join(", ") },
          { label: "Region", value: account.region ?? "-" },
          { label: "Workspaces", value: formatCount(account.workspace_count) },
          { label: "Created", value: formatTimestamp(account.created_at) },
          ...(account.suspended_at ? [{ label: "Suspended", value: formatTimestamp(account.suspended_at) }] : []),
          { label: "Account id", value: account.id, mono: true },
        ]}
      />
    </Card>
  );
}

/** `now` is when the record was fetched (0 before the first fetch: then the timestamp alone). */
function DeploymentCard({ account, now }: { account: Account; now: number }) {
  const deployment = account.deployment;
  const lastSeen = deployment?.last_seen_at ?? null;
  return (
    <Card title="BYOC deployment" description="Health and usage only, as the deployment last reported them. The platform never connects to it.">
      <Facts
        items={[
          { label: "Release channel", value: deployment?.release_channel ?? "-" },
          { label: "Version", value: deployment?.version ?? "Not reported yet", mono: Boolean(deployment?.version) },
          {
            label: "Last seen",
            value: lastSeen === null ? "Never - the deployment has not pulled its record yet" : now > 0 ? <span title={formatTimestamp(lastSeen)}>{formatRelative(lastSeen, now)}</span> : formatTimestamp(lastSeen),
          },
        ]}
      />
    </Card>
  );
}

/** Where the account's admins sign in - to hand to its first account admin. */
function ConsoleCard({ account }: { account: Account }) {
  const target = accountConsoleUrl(account, currentWhere());
  if (target.kind === "byoc") {
    return (
      <Card title="Account console">
        <p className="text-xs text-muted">Served by the account&apos;s own BYOC deployment, on its domain; the platform does not know that address.</p>
      </Card>
    );
  }
  return (
    <Card
      title="Account console"
      description={
        target.kind === "host"
          ? "Send this address to the account's admins. Platform sessions do not carry over to it."
          : "Per-console hosts are off (LAKE_WEB_DOMAIN unset): the account is chosen at sign-in."
      }
    >
      <dl className="grid grid-cols-1 gap-x-6 gap-y-2.5 sm:grid-cols-[max-content_1fr]">
        <CopyValue label="URL" value={target.url} />
      </dl>
    </Card>
  );
}
