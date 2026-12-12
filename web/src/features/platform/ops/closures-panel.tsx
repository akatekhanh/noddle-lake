"use client";

import { useState } from "react";
import { Button, Card, ConfirmDialog, DataTable, EmptyState, useToast, type Column } from "@/components/kit";
import { ClosureStatePill } from "@/features/billing/closure-card";
import type { AccountClosure } from "@/lib/api/endpoints/platform-ops";
import { formatTimestamp } from "@/lib/format";
import { useAccounts } from "../queries";
import { useClosures, useDecideClosure } from "../ops-queries";

type Pending = { closure: AccountClosure; decision: "confirm" | "cancel" };

/** Open closures: requested by an account admin, confirmed (closing, in the export window) by a platform admin. */
export function ClosuresPanel() {
  const closures = useClosures();
  const accounts = useAccounts(null);
  const decide = useDecideClosure();
  const { toast } = useToast();
  const [pending, setPending] = useState<Pending | null>(null);
  const names = new Map((accounts.data ?? []).map((a) => [a.id, a.name]));
  const name = (id: string) => names.get(id) ?? id;
  const columns: Column<AccountClosure>[] = [
    { id: "account", header: "Account", cell: (r) => <span className="font-mono text-xs">{name(r.account_id)}</span>, sortValue: (r) => name(r.account_id) },
    { id: "state", header: "State", cell: (r) => <ClosureStatePill state={r.state} />, sortValue: (r) => r.state },
    { id: "reason", header: "Reason", flex: true, hideBelow: "sm", cell: (r) => r.reason || "-" },
    { id: "requested", header: "Requested", numeric: true, hideBelow: "md", cell: (r) => `${formatTimestamp(r.requested_at)} by ${r.requested_by}`, sortValue: (r) => r.requested_at },
    { id: "export", header: "Export ends", numeric: true, cell: (r) => formatTimestamp(r.export_ends_at), sortValue: (r) => r.export_ends_at ?? 0 },
    {
      id: "actions",
      header: "",
      cell: (r) => (
        <div className="flex justify-end gap-1.5">
          {r.state === "requested" ? (
            <Button size="sm" variant="destructive" onClick={() => setPending({ closure: r, decision: "confirm" })}>
              Confirm
            </Button>
          ) : null}
          <Button size="sm" onClick={() => setPending({ closure: r, decision: "cancel" })}>
            Cancel closure
          </Button>
        </div>
      ),
    },
  ];
  const confirm = pending?.decision === "confirm";
  return (
    <>
      <Card flush title="Account closures" description="Confirming makes the account read-only for a 30-day export window; then it is marked deleted (the data purge is a recorded stub in this phase).">
        <DataTable
          aria-label="Account closures"
          columns={columns}
          rows={closures.data}
          rowKey={(r) => r.account_id}
          error={closures.error}
          onRetry={() => void closures.refetch()}
          defaultSort={{ id: "requested", desc: true }}
          empty={<EmptyState kind="no-data" title="No open closures" />}
        />
      </Card>
      {pending ? (
        <ConfirmDialog
          open
          onOpenChange={(o) => (o ? undefined : setPending(null))}
          title={confirm ? "Confirm account closure" : "Cancel account closure"}
          tone={confirm ? "destructive" : "default"}
          confirmLabel={confirm ? "Confirm closure" : "Cancel closure"}
          description={
            confirm
              ? `${name(pending.closure.account_id)} becomes read-only now and is deleted after its export window.`
              : `${name(pending.closure.account_id)} stays (or becomes) active again.`
          }
          pending={decide.isPending}
          error={decide.error}
          onConfirm={() =>
            decide.mutate(
              { accountId: pending.closure.account_id, decision: pending.decision },
              {
                onSuccess: () => {
                  toast({ title: confirm ? "Closure confirmed" : "Closure cancelled" });
                  setPending(null);
                },
              },
            )
          }
        />
      ) : null}
    </>
  );
}
