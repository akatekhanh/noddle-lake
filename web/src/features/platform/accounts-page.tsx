"use client";

import { Building, Plus } from "lucide-react";
import { useState } from "react";
import { Button, Card, PageBody, PageHeader, Select, Toolbar, type SelectOption } from "@/components/kit";
import { FilterTiles, useListShortcuts } from "@/components/patterns";
import { DEPLOYMENT_MODES, MODE_LABEL } from "@/features/tenancy/labels";
import { countBy, includesText } from "@/lib/format";
import type { AccountStatus, DeploymentMode } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import { AccountSlideOver } from "./account-slide-over";
import { AccountsTable } from "./accounts-table";
import { CreateAccountDialog } from "./create-account-dialog";
import { useAccounts } from "./queries";

const ANY = "any";

const STATUS_OPTIONS: SelectOption[] = [
  { value: ANY, label: "Any status" },
  { value: "trial", label: "Trial" },
  { value: "active", label: "Active" },
  { value: "suspended", label: "Suspended" },
  { value: "closing", label: "Closing" },
  { value: "deleted", label: "Deleted" },
];

const STATUSES: AccountStatus[] = ["trial", "active", "suspended", "closing", "deleted"];

const MODE_OPTIONS: SelectOption[] = [{ value: ANY, label: "Any mode" }, ...DEPLOYMENT_MODES.map((mode) => ({ value: mode, label: MODE_LABEL[mode] }))];

function asStatus(value: string | null): AccountStatus | null {
  return STATUSES.find((status) => status === value) ?? null;
}

function asMode(value: string | null): DeploymentMode | null {
  return DEPLOYMENT_MODES.find((mode) => mode === value) ?? null;
}

/** /platform/accounts: every tenant account; filter by name, status (server side) and mode; detail in a slide-over. */
export function AccountsPage() {
  const { get, patch } = useUrlState();
  const status = asStatus(get("status"));
  const mode = asMode(get("mode"));
  const filter = get("q") ?? "";
  const accounts = useAccounts(status);
  const [creating, setCreating] = useState(false);
  useListShortcuts({ onNew: () => setCreating(true) });
  // Tiles count every account (the unfiltered list, cached); a tile sets the server-side status filter.
  const everyone = useAccounts(null);
  const byStatus = everyone.data ? countBy(everyone.data, (a) => a.status) : undefined;
  const rows = accounts.data?.filter(
    (a) => (mode === null || a.deployment_mode === mode) && (includesText(a.name, filter) || includesText(a.display_name ?? "", filter)),
  );

  return (
    <PageBody>
      <PageHeader
        title="Accounts"
        icon={Building}
        description="Every tenant on the platform, as a record. Creating an account provisions its metastore, default workspace and system catalog, and makes its first admin; from then on the account's own admins run it."
        actions={
          <Button variant="primary" icon={Plus} onClick={() => setCreating(true)} aria-keyshortcuts="n">
            Create account
          </Button>
        }
      />
      <FilterTiles<AccountStatus>
        aria-label="Accounts by status"
        value={status}
        onChange={(next) => patch({ status: next, page: null })}
        tiles={[
          { value: null, label: "Accounts", count: everyone.data?.length, hint: everyone.data ? `${everyone.data.reduce((n, a) => n + a.workspace_count, 0)} workspaces` : undefined },
          ...STATUSES.filter((s) => s !== "deleted").map((s) => ({
            value: s,
            label: STATUS_OPTIONS.find((o) => o.value === s)!.label,
            count: byStatus ? (byStatus[s] ?? 0) : undefined,
            alert: s === "suspended",
          })),
        ]}
      />
      <Toolbar search={{ value: filter, onChange: (value) => patch({ q: value, page: null }), placeholder: "Filter accounts" }}>
        <div className="w-36">
          <Select aria-label="Status" value={status ?? ANY} onValueChange={(value) => patch({ status: value === ANY ? null : value, page: null })} options={STATUS_OPTIONS} />
        </div>
        <div className="w-32">
          <Select aria-label="Mode" value={mode ?? ANY} onValueChange={(value) => patch({ mode: value === ANY ? null : value, page: null })} options={MODE_OPTIONS} />
        </div>
      </Toolbar>
      <Card flush>
        <AccountsTable
          rows={rows}
          error={accounts.error}
          onRetry={() => void accounts.refetch()}
          onOpen={(account) => patch({ drawer: account.id }, "push")}
          filtered={filter !== "" || status !== null || mode !== null}
          activeId={get("drawer")}
        />
      </Card>
      <CreateAccountDialog open={creating} onOpenChange={setCreating} />
      <AccountSlideOver id={get("drawer")} initial={accounts.data?.find((a) => a.id === get("drawer"))} onClose={() => patch({ drawer: null })} />
    </PageBody>
  );
}
