"use client";

import { UserCog } from "lucide-react";
import { Card, Chip, DataTable, EmptyState, PageBody, PageHeader, Select, SlideOver, Toolbar, type Column, type SelectOption } from "@/components/kit";
import type { StaffAction, StaffMember } from "@/lib/api/endpoints/platform-ops";
import { formatTimestamp } from "@/lib/format";
import { useUrlState } from "@/lib/url-state";
import { useAccounts } from "../queries";
import { usePlatformAudit, useStaff } from "../ops-queries";
import { Facts } from "./facts";

export const ROLE_LABEL: Record<string, string> = { PLATFORM_ADMIN: "Platform admin", BILLING_ADMIN: "Billing admin", SUPPORT: "Support", VIEWER: "Viewer" };

const ANY = "any";

const staffColumns: Column<StaffMember>[] = [
  { id: "name", header: "Name", flex: true, cell: (r) => <span className="font-mono text-xs">{r.name}</span>, sortValue: (r) => r.name },
  {
    id: "roles",
    header: "Roles",
    cell: (r) => (
      <div className="flex flex-wrap gap-1">
        {r.roles.map((role) => (
          <Chip key={role}>{ROLE_LABEL[role] ?? role}</Chip>
        ))}
      </div>
    ),
  },
];

/** /platform/staff: who holds which staff role, and every staff action (platform audit log). */
export function PlatformStaffPage() {
  const { get, patch } = useUrlState();
  const accountId = get("account");
  const actor = get("actor") ?? "";
  const staff = useStaff();
  const accounts = useAccounts(null);
  const audit = usePlatformAudit(accountId, actor.trim() || null);
  const names = new Map((accounts.data ?? []).map((a) => [a.id, a.name]));
  const accountOptions: SelectOption[] = [{ value: ANY, label: "Any account" }, ...(accounts.data ?? []).map((a) => ({ value: a.id, label: a.name }))];
  const open = audit.data?.events.find((e) => e.id === get("drawer")) ?? null;
  const auditColumns: Column<StaffAction>[] = [
    { id: "at", header: "Time", cell: (r) => formatTimestamp(r.at), sortValue: (r) => r.at },
    { id: "actor", header: "Who", cell: (r) => <span className="font-mono text-xs break-all">{r.actor}</span>, sortValue: (r) => r.actor },
    { id: "action", header: "Action", cell: (r) => r.action, sortValue: (r) => r.action },
    { id: "account", header: "Account", hideBelow: "sm", cell: (r) => (r.account_id ? (names.get(r.account_id) ?? r.account_id) : "-") },
    { id: "target", header: "Target", flex: true, hideBelow: "md", cell: (r) => r.target ?? "-" },
  ];
  return (
    <PageBody>
      <PageHeader
        title="Staff"
        icon={UserCog}
        description="Staff roles come from the deployment's configuration (LAKE_PLATFORM_ADMINS, _BILLING_ADMINS, _SUPPORT, _VIEWERS). Every staff action is in the platform audit log, with its account and the record before and after."
      />
      <div className="flex flex-col gap-4">
        <Card flush title="Staff and roles">
          <DataTable
            aria-label="Staff"
            columns={staffColumns}
            rows={staff.data}
            rowKey={(r) => r.name}
            error={staff.error}
            onRetry={() => void staff.refetch()}
            defaultSort={{ id: "name", desc: false }}
            empty={<EmptyState kind="no-data" title="No staff configured" />}
          />
        </Card>
        <div>
          <Toolbar search={{ value: actor, onChange: (value) => patch({ actor: value || null }), placeholder: "Filter by who" }}>
            <div className="w-48">
              <Select aria-label="Account" value={accountId ?? ANY} onValueChange={(value) => patch({ account: value === ANY ? null : value })} options={accountOptions} />
            </div>
          </Toolbar>
          <Card flush title="Platform audit log" description="Newest first; the latest 50 actions for these filters.">
            <DataTable
              aria-label="Platform audit log"
              columns={auditColumns}
              rows={audit.data?.events}
              rowKey={(r) => r.id}
              error={audit.error}
              onRetry={() => void audit.refetch()}
              onRowClick={(r) => patch({ drawer: r.id }, "push")}
              defaultSort={{ id: "at", desc: true }}
              empty={<EmptyState kind="no-data" title="No staff actions" />}
            />
          </Card>
        </div>
      </div>
      <SlideOver open={open !== null} onOpenChange={(o) => (o ? undefined : patch({ drawer: null }))} title={open?.action ?? "Action"} subtitle={open ? formatTimestamp(open.at) : undefined}>
        {open ? <ActionDetail action={open} accountName={open.account_id ? names.get(open.account_id) : undefined} /> : null}
      </SlideOver>
    </PageBody>
  );
}

function ActionDetail({ action, accountName }: { action: StaffAction; accountName: string | undefined }) {
  const json = (v: unknown) => (v === null || v === undefined ? "-" : JSON.stringify(v, null, 2));
  return (
    <div className="flex flex-col gap-4">
      <Card title="Action">
        <Facts
          items={[
            { label: "Who", value: action.actor, mono: true },
            { label: "Roles", value: action.roles.map((r) => ROLE_LABEL[r] ?? r).join(", ") || "-" },
            { label: "Account", value: accountName ?? action.account_id ?? "-" },
            { label: "Target", value: action.target ?? "-" },
          ]}
        />
      </Card>
      {(["before", "after"] as const).map((k) => (
        <Card key={k} title={k === "before" ? "Before" : "After"}>
          <pre className="overflow-x-auto font-mono text-xs whitespace-pre-wrap text-foreground">{json(action[k])}</pre>
        </Card>
      ))}
    </div>
  );
}
