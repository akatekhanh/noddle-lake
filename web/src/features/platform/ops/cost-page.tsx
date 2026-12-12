"use client";

import { Coins } from "lucide-react";
import { useState } from "react";
import { Card, DataTable, EmptyState, PageBody, PageHeader, Select, StatTile, Toolbar, type Column, type SelectOption } from "@/components/kit";
import { MODE_LABEL } from "@/features/tenancy/labels";
import { formatMoney } from "@/features/billing/ledger/money";
import type { RatedRow } from "@/lib/api/endpoints/billing-ledger";
import type { UsageQuery } from "@/lib/api/endpoints/platform-ops";
import type { Account, DeploymentMode, UsageRow } from "@/lib/api/types";
import { formatCount } from "@/lib/format";
import { useUrlState } from "@/lib/url-state";
import { useRatedUsage } from "./billing/queries";
import { usePlatformUsage } from "../ops-queries";
import { useAccounts } from "../queries";

// /platform/cost: NU per account, deployment mode and day from the usage
// ledger, with the rated amount (ADR-034 price books) beside it. Cloud cost
// and margin need a cost source, which is not connected, so none are shown.

const DAY_MS = 86_400_000;

const WINDOWS: SelectOption[] = [
  { value: "7", label: "Last 7 days" },
  { value: "30", label: "Last 30 days" },
  { value: "90", label: "Last 90 days" },
];

type View = "account" | "mode" | "day";

const VIEWS: SelectOption[] = [
  { value: "account", label: "By account" },
  { value: "mode", label: "By mode" },
  { value: "day", label: "By day" },
];

type Line = { key: string; label: string; mode: DeploymentMode | null; accounts: number; nu: number; rated?: number };

function formatNu(value: number): string {
  const digits = value >= 100 ? 0 : value >= 1 ? 2 : 4;
  return `${new Intl.NumberFormat(undefined, { maximumFractionDigits: digits }).format(value)} NU`;
}

function modeLabel(mode: DeploymentMode | null): string {
  return mode ? MODE_LABEL[mode] : "Unknown";
}

function lineKey(accountId: string, day: number | null, view: View, accounts: Map<string, Account>): string {
  if (view === "account") return accountId;
  if (view === "mode") return accounts.get(accountId)?.deployment_mode ?? "unknown";
  return String(day ?? 0);
}

/** Rated amounts (micros, every meter) summed by the same keys as costLines. */
export function ratedByLine(rows: RatedRow[], view: View, accounts: Map<string, Account>): Map<string, number> {
  const out = new Map<string, number>();
  for (const r of rows) {
    if (!r.account_id) continue;
    const key = lineKey(r.account_id, r.day, view, accounts);
    out.set(key, (out.get(key) ?? 0) + r.amount_micros);
  }
  return out;
}

/** NU rows summed by the view's key; `accounts` counts the distinct accounts in each line. */
export function costLines(rows: UsageRow[], view: View, accounts: Map<string, Account>): Line[] {
  const lines = new Map<string, Line & { ids: Set<string> }>();
  for (const r of rows) {
    if (r.unit !== "NU" || !r.account_id) continue;
    const account = accounts.get(r.account_id);
    const mode = account?.deployment_mode ?? null;
    let key: string;
    let label: string;
    if (view === "account") {
      key = r.account_id;
      label = account?.name ?? r.account_id;
    } else if (view === "mode") {
      key = mode ?? "unknown";
      label = modeLabel(mode);
    } else {
      key = String(r.day ?? 0);
      label = r.day == null ? "-" : new Date(r.day).toISOString().slice(0, 10);
    }
    const line = lines.get(key) ?? { key, label, mode: view === "day" ? null : mode, accounts: 0, nu: 0, ids: new Set<string>() };
    line.nu += r.quantity;
    line.ids.add(r.account_id);
    line.accounts = line.ids.size;
    lines.set(key, line);
  }
  return [...lines.values()].map((l) => ({ key: l.key, label: l.label, mode: l.mode, accounts: l.accounts, nu: l.nu }));
}

function columns(view: View, total: number): Column<Line>[] {
  const rated: Column<Line> = { id: "rated", header: "Rated", numeric: true, cell: (r) => (r.rated === undefined ? "-" : formatMoney(r.rated)), sortValue: (r) => r.rated ?? 0 };
  const share: Column<Line> = {
    id: "share",
    header: "Share",
    numeric: true,
    hideBelow: "sm",
    cell: (r) => (total > 0 ? `${((r.nu / total) * 100).toFixed(1)}%` : "-"),
    sortValue: (r) => r.nu,
  };
  const nu: Column<Line> = { id: "nu", header: "NU", numeric: true, cell: (r) => formatNu(r.nu), sortValue: (r) => r.nu };
  const accounts: Column<Line> = { id: "accounts", header: "Accounts", numeric: true, cell: (r) => formatCount(r.accounts), sortValue: (r) => r.accounts };
  if (view === "account") {
    return [
      { id: "account", header: "Account", flex: true, cell: (r) => r.label, sortValue: (r) => r.label },
      { id: "mode", header: "Mode", hideBelow: "sm", cell: (r) => modeLabel(r.mode), sortValue: (r) => r.mode ?? "" },
      nu,
      share,
      rated,
    ];
  }
  if (view === "mode") return [{ id: "mode", header: "Mode", flex: true, cell: (r) => r.label, sortValue: (r) => r.label }, accounts, nu, share, rated];
  return [{ id: "day", header: "Day (UTC)", flex: true, cell: (r) => r.label, sortValue: (r) => Number(r.key) }, accounts, nu, share, rated];
}

export function PlatformCostPage() {
  const { get, patch } = useUrlState();
  const days = WINDOWS.some((w) => w.value === get("days")) ? get("days")! : "30";
  const view = (VIEWS.find((v) => v.value === get("view"))?.value ?? "account") as View;
  // Whole UTC days, fixed when the page opens, so the query key is stable.
  const [end] = useState(() => Math.ceil(Date.now() / DAY_MS) * DAY_MS);
  const query: UsageQuery = { start_time: end - Number(days) * DAY_MS, end_time: end, group_by: ["account", "day"] };
  const usage = usePlatformUsage(query);
  const ratedUsage = useRatedUsage({ start_time: query.start_time, end_time: query.end_time, group_by: ["account", "day"] });
  const accountList = useAccounts(null);
  const byId = new Map((accountList.data ?? []).map((a) => [a.id, a]));
  const rows = usage.data?.rows;
  const ratedRows = ratedUsage.data?.rows;
  const rated = ratedRows ? ratedByLine(ratedRows, view, byId) : null;
  const lines = rows ? costLines(rows, view, byId).map((l) => ({ ...l, rated: rated ? (rated.get(l.key) ?? 0) : undefined })) : undefined;
  const ratedTotal = ratedUsage.data?.total_micros;
  const total = lines?.reduce((sum, l) => sum + l.nu, 0) ?? 0;
  const modes = rows ? costLines(rows, "mode", byId).sort((a, b) => b.nu - a.nu) : undefined;
  const accountsWithUsage = rows ? costLines(rows, "account", byId).length : 0;
  const loading = rows === undefined;

  return (
    <PageBody>
      <PageHeader
        title="Cost"
        icon={Coins}
        description="Platform work per account, deployment mode and day, in NU from the usage ledger. Never shown to accounts."
      />
      <div className="flex flex-col gap-4">
        <Toolbar>
          <div className="flex flex-wrap gap-2">
            <div className="w-40">
              <Select aria-label="Window" value={days} onValueChange={(value) => patch({ days: value })} options={WINDOWS} />
            </div>
            <div className="w-40">
              <Select aria-label="Group by" value={view} onValueChange={(value) => patch({ view: value })} options={VIEWS} />
            </div>
          </div>
        </Toolbar>
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4">
          <StatTile label="Total NU" value={formatNu(total)} loading={loading} />
          <StatTile label="Rated" value={ratedTotal === undefined ? "-" : formatMoney(ratedTotal)} hint="Every meter, before credits" loading={ratedUsage.isPending && !ratedUsage.error} />
          <StatTile label="Accounts with usage" value={formatCount(accountsWithUsage)} loading={loading} />
          <StatTile
            label="Top mode"
            value={modes && modes[0] ? modeLabel(modes[0].mode) : "-"}
            hint={modes && modes[0] && total > 0 ? `${((modes[0].nu / total) * 100).toFixed(0)}% of NU` : undefined}
            loading={loading}
          />
        </div>
        <Card flush title="NU" description="Normalized units, with the rated amount of every meter (storage, bytes and tokens included) beside them.">
          <DataTable
            aria-label="NU"
            columns={columns(view, total)}
            rows={lines}
            rowKey={(r) => r.key}
            error={usage.error}
            onRetry={() => void usage.refetch()}
            defaultSort={view === "day" ? { id: "day", desc: true } : { id: "nu", desc: true }}
            empty={<EmptyState kind="no-data" title="No NU in this window" description="Usage is rolled up hourly into the ledger; see Billing to roll up now." />}
          />
        </Card>
        <Card title="Cloud cost is not connected" description="Revenue is rated; cost is not.">
          <p className="text-[13px] text-muted">
            Rated amounts come from the price books on Billing. Cloud cost and margin per account and plan need a cloud cost source, which is not connected yet.
          </p>
        </Card>
      </div>
    </PageBody>
  );
}
