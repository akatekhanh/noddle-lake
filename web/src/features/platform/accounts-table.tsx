"use client";

import { DataTable, EmptyState, type Column } from "@/components/kit";
import { AccountStatusPill } from "@/features/tenancy/account-status";
import { MODE_LABEL } from "@/features/tenancy/labels";
import { CopyButton, PrincipalChip, RelativeTime } from "@/components/patterns";
import { formatCount } from "@/lib/format";
import type { Account } from "@/lib/api/types";

const columns: Column<Account>[] = [
  {
    id: "name",
    header: "Account",
    flex: true,
    cell: (row) => (
      <div className="flex min-w-0 flex-col">
        <span className="font-mono text-xs font-medium break-all text-ink">{row.name}</span>
        {row.display_name ? <span className="text-[11px] break-words text-muted">{row.display_name}</span> : null}
        <span className="mt-0.5 flex items-center gap-1 text-[11px] text-muted">
          first admin <PrincipalChip name={row.first_admin} />
        </span>
      </div>
    ),
    sortValue: (row) => row.name,
    flags: (row) => [...(row.products ?? []), ...(row.engines ?? [])],
  },
  { id: "mode", header: "Mode", cell: (row) => MODE_LABEL[row.deployment_mode], sortValue: (row) => row.deployment_mode },
  { id: "region", header: "Region", cell: (row) => row.region ?? "-", sortValue: (row) => row.region ?? "", hideBelow: "md" },
  { id: "status", header: "Status", cell: (row) => <AccountStatusPill status={row.status} />, sortValue: (row) => row.status },
  { id: "workspaces", header: "Workspaces", numeric: true, cell: (row) => formatCount(row.workspace_count), sortValue: (row) => row.workspace_count, hideBelow: "sm" },
  { id: "created", header: "Created", cell: (row) => <RelativeTime ms={row.created_at} />, sortValue: (row) => row.created_at, hideBelow: "md" },
];

type Props = {
  rows: Account[] | undefined;
  error: unknown;
  onRetry: () => void;
  onOpen: (account: Account) => void;
  filtered: boolean;
  activeId?: string | null;
};

/** Accounts as records: name, mode, region, status, workspace count, creation. Never anything inside an account. */
export function AccountsTable({ rows, error, onRetry, onOpen, filtered, activeId = null }: Props) {
  return (
    <DataTable
      aria-label="Accounts"
      columns={columns}
      rows={rows}
      rowKey={(row) => row.id}
      error={error}
      onRetry={onRetry}
      onRowClick={onOpen}
      activeKey={activeId}
      rowActions={(row) => <CopyButton value={row.id} label={`Copy id of ${row.name}`} />}
      defaultSort={{ id: "name", desc: false }}
      empty={
        filtered ? (
          <EmptyState kind="no-matches" description="No account matches these filters." />
        ) : (
          <EmptyState kind="no-data" title="No accounts" description="Create the first tenant account with its first account admin." />
        )
      }
    />
  );
}
