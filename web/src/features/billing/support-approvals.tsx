"use client";

import { useState } from "react";
import { Button, Card, ConfirmDialog, DataTable, EmptyState, StatusPill, useToast, type Column } from "@/components/kit";
import { formatTimestamp } from "@/lib/format";
import type { SupportDecision } from "@/lib/api/endpoints/billing";
import type { SupportAccess, SupportState } from "@/lib/api/endpoints/platform-ops";
import { useAccountSupportAccess, useDecideSupportAccess } from "./queries";

// Support access requests from platform staff (business-spec
// platform_operations.support_access): read-only, at most 72 hours, only
// after an account admin approves. Every read under a grant is in the
// account's audit log.

const PILL: Record<SupportState, { status: string; label: string }> = {
  pending: { status: "pending", label: "Pending" },
  approved: { status: "ready", label: "Approved" },
  denied: { status: "cancelled", label: "Denied" },
  revoked: { status: "cancelled", label: "Revoked" },
  withdrawn: { status: "cancelled", label: "Withdrawn" },
  expired: { status: "unknown", label: "Expired" },
};

export function SupportStatePill({ state }: { state: SupportState }) {
  return <StatusPill status={PILL[state].status} label={PILL[state].label} />;
}

const VERB: Record<SupportDecision, { title: string; label: string; tone: "default" | "destructive" }> = {
  approve: { title: "Approve support access", label: "Approve", tone: "default" },
  deny: { title: "Deny support access", label: "Deny", tone: "destructive" },
  revoke: { title: "Revoke support access", label: "Revoke", tone: "destructive" },
};

export function SupportApprovals() {
  const requests = useAccountSupportAccess();
  const decide = useDecideSupportAccess();
  const { toast } = useToast();
  const [pending, setPending] = useState<{ access: SupportAccess; decision: SupportDecision } | null>(null);
  const columns: Column<SupportAccess>[] = [
    { id: "who", header: "Requested by", cell: (r) => <span className="font-mono text-xs">{r.requested_by}</span>, sortValue: (r) => r.requested_by },
    { id: "reason", header: "Reason", flex: true, cell: (r) => r.reason },
    { id: "hours", header: "Duration", numeric: true, cell: (r) => `${r.duration_hours} h`, sortValue: (r) => r.duration_hours, hideBelow: "sm" },
    { id: "state", header: "State", cell: (r) => <SupportStatePill state={r.state} />, sortValue: (r) => r.state },
    {
      id: "when",
      header: "Requested / expires",
      numeric: true,
      hideBelow: "md",
      cell: (r) => (r.expires_at ? `until ${formatTimestamp(r.expires_at)}` : formatTimestamp(r.requested_at)),
      sortValue: (r) => r.requested_at,
    },
    {
      id: "actions",
      header: "",
      cell: (r) => (
        <div className="flex justify-end gap-1.5">
          {r.state === "pending" ? (
            <>
              <Button size="sm" variant="primary" onClick={() => setPending({ access: r, decision: "approve" })}>
                Approve
              </Button>
              <Button size="sm" onClick={() => setPending({ access: r, decision: "deny" })}>
                Deny
              </Button>
            </>
          ) : null}
          {r.state === "approved" ? (
            <Button size="sm" variant="destructive" onClick={() => setPending({ access: r, decision: "revoke" })}>
              Revoke
            </Button>
          ) : null}
        </div>
      ),
    },
  ];
  const verb = pending ? VERB[pending.decision] : null;
  return (
    <Card flush title="Support access" description="Platform staff ask before they look. An approved grant is read-only, ends on its own after its duration, and every read is in your audit log.">
      <DataTable
        aria-label="Support access requests"
        columns={columns}
        rows={requests.data}
        rowKey={(r) => r.id}
        error={requests.error}
        onRetry={() => void requests.refetch()}
        defaultSort={{ id: "when", desc: true }}
        empty={<EmptyState kind="no-data" title="No support requests" description="When platform support asks to look at this account, the request shows here for you to approve or deny." />}
      />
      {pending && verb ? (
        <ConfirmDialog
          open
          onOpenChange={(open) => (open ? undefined : setPending(null))}
          title={verb.title}
          tone={verb.tone}
          confirmLabel={verb.label}
          pending={decide.isPending}
          error={decide.error}
          description={
            pending.decision === "approve" ? (
              <>
                <span className="font-mono">{pending.access.requested_by}</span> gets read-only access to this account&apos;s records for {pending.access.duration_hours} hours: &quot;{pending.access.reason}&quot;.
              </>
            ) : (
              <>
                <span className="font-mono">{pending.access.requested_by}</span> {pending.decision === "deny" ? "will not get access." : "loses access now."}
              </>
            )
          }
          onConfirm={() =>
            decide.mutate(
              { id: pending.access.id, decision: pending.decision },
              {
                onSuccess: () => {
                  toast({ title: `Support access ${pending.decision === "approve" ? "approved" : pending.decision === "deny" ? "denied" : "revoked"}` });
                  setPending(null);
                },
              },
            )
          }
        />
      ) : null}
    </Card>
  );
}
