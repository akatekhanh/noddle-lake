"use client";

import { LifeBuoy, Plus } from "lucide-react";
import { useState } from "react";
import { Button, Card, ConfirmDialog, DataTable, EmptyState, PageBody, PageHeader, TabPanel, Tabs, useToast, type Column } from "@/components/kit";
import { SupportStatePill } from "@/features/billing/support-approvals";
import type { SupportAccess } from "@/lib/api/endpoints/platform-ops";
import { formatTimestamp } from "@/lib/format";
import { useUrlState } from "@/lib/url-state";
import { useAccounts } from "../queries";
import { useSupportRequests, useWithdrawSupport } from "../ops-queries";
import { ClosuresPanel } from "./closures-panel";
import { NoticesPanel } from "./notices-panel";
import { RequestSupportDialog } from "./request-support-dialog";
import { SupportViewSlideOver } from "./support-view";

const TABS = [
  { value: "access", label: "Access requests" },
  { value: "notices", label: "Notices" },
  { value: "closures", label: "Closures" },
];

/** /platform/support: support access requests, notices and banners, account closures. */
export function PlatformSupportPage() {
  const { get, patch } = useUrlState();
  const tab = TABS.some((t) => t.value === get("tab")) ? get("tab")! : "access";
  return (
    <PageBody>
      <PageHeader
        title="Support"
        icon={LifeBuoy}
        description="Staff ask an account's admins before they look: read-only, at most 72 hours, every read in the account's audit log. Notices reach every account or chosen ones as banners."
      />
      <Tabs aria-label="Support views" value={tab} onValueChange={(next) => patch({ tab: next === "access" ? null : next, drawer: null }, "push")} items={TABS}>
        <TabPanel value="access">{tab === "access" ? <AccessRequests /> : null}</TabPanel>
        <TabPanel value="notices">{tab === "notices" ? <NoticesPanel /> : null}</TabPanel>
        <TabPanel value="closures">{tab === "closures" ? <ClosuresPanel /> : null}</TabPanel>
      </Tabs>
    </PageBody>
  );
}

function AccessRequests() {
  const { get, patch } = useUrlState();
  const requests = useSupportRequests();
  const accounts = useAccounts(null);
  const withdraw = useWithdrawSupport();
  const { toast } = useToast();
  const [asking, setAsking] = useState(false);
  const [withdrawing, setWithdrawing] = useState<SupportAccess | null>(null);
  const names = new Map((accounts.data ?? []).map((a) => [a.id, a.name]));
  const columns: Column<SupportAccess>[] = [
    { id: "account", header: "Account", cell: (r) => <span className="font-mono text-xs">{names.get(r.account_id) ?? r.account_id}</span>, sortValue: (r) => names.get(r.account_id) ?? r.account_id },
    { id: "who", header: "Requested by", hideBelow: "sm", cell: (r) => r.requested_by, sortValue: (r) => r.requested_by },
    { id: "reason", header: "Reason", flex: true, cell: (r) => r.reason },
    { id: "state", header: "State", cell: (r) => <SupportStatePill state={r.state} />, sortValue: (r) => r.state },
    { id: "requested", header: "Requested", numeric: true, hideBelow: "md", cell: (r) => formatTimestamp(r.requested_at), sortValue: (r) => r.requested_at },
    {
      id: "actions",
      header: "",
      cell: (r) => (
        <div className="flex justify-end gap-1.5">
          {r.state === "approved" ? (
            <Button size="sm" variant="primary" onClick={(e) => (e.stopPropagation(), patch({ drawer: r.id }, "push"))}>
              Open view
            </Button>
          ) : null}
          {r.state === "pending" || r.state === "approved" ? (
            <Button size="sm" onClick={(e) => (e.stopPropagation(), setWithdrawing(r))}>
              Withdraw
            </Button>
          ) : null}
        </div>
      ),
    },
  ];
  return (
    <>
      <Card
        flush
        title="Access requests"
        actions={
          <Button size="sm" variant="primary" icon={Plus} onClick={() => setAsking(true)}>
            Request access
          </Button>
        }
      >
        <DataTable
          aria-label="Support access requests"
          columns={columns}
          rows={requests.data}
          rowKey={(r) => r.id}
          error={requests.error}
          onRetry={() => void requests.refetch()}
          defaultSort={{ id: "requested", desc: true }}
          empty={<EmptyState kind="no-data" title="No requests" description="Ask an account's admins for time-bound read-only access when a ticket needs it." />}
        />
      </Card>
      <RequestSupportDialog open={asking} onOpenChange={setAsking} accounts={accounts.data ?? []} />
      <ConfirmDialog
        open={withdrawing !== null}
        onOpenChange={(o) => (o ? undefined : setWithdrawing(null))}
        title="Withdraw support access"
        description="The request ends now; an approved grant stops working at once."
        confirmLabel="Withdraw"
        pending={withdraw.isPending}
        error={withdraw.error}
        onConfirm={() =>
          withdrawing &&
          withdraw.mutate(withdrawing.id, {
            onSuccess: () => {
              toast({ title: "Support access withdrawn" });
              setWithdrawing(null);
            },
          })
        }
      />
      <SupportViewSlideOver id={get("drawer")} onClose={() => patch({ drawer: null })} />
    </>
  );
}
