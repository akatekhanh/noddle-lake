"use client";

import { Card, DataTable, EmptyState, ErrorBanner, SlideOver, StatusPill, type Column } from "@/components/kit";
import { AccountStatusPill } from "@/features/tenancy/account-status";
import type { SupportAccountView as SupportView } from "@/lib/api/types";
import { formatTimestamp } from "@/lib/format";
import { useSupportView } from "../ops-queries";
import { Facts } from "./facts";

type Job = SupportView["jobs"][number];

const jobColumns: Column<Job>[] = [
  { id: "kind", header: "Kind", cell: (r) => r.kind, sortValue: (r) => r.kind },
  { id: "status", header: "Status", cell: (r) => <StatusPill status={r.status} label={r.status} />, sortValue: (r) => r.status },
  { id: "owner", header: "Owner", hideBelow: "sm", cell: (r) => <span className="font-mono text-xs break-all">{r.owner}</span> },
  { id: "created", header: "Created", numeric: true, cell: (r) => formatTimestamp(r.created_at), sortValue: (r) => r.created_at },
];

/**
 * getSupportAccountView under an approved grant: the account record, its
 * workspaces and recent job metadata - no payloads, results, errors or
 * data. Each open is written to the account's audit log.
 */
export function SupportViewSlideOver({ id, onClose }: { id: string | null; onClose: () => void }) {
  const view = useSupportView(id);
  const data = view.data;
  return (
    <SlideOver open={id !== null} onOpenChange={(o) => (o ? undefined : onClose())} title={data?.account.name ?? "Support view"} subtitle="Read-only, under an approved grant">
      {view.error ? <ErrorBanner error={view.error} /> : null}
      {data ? (
        <div className="flex flex-col gap-4">
          <Card title="Grant">
            <Facts
              items={[
                { label: "Reason", value: data.access.reason },
                { label: "Expires", value: formatTimestamp(data.access.expires_at) },
                { label: "Approved by", value: data.access.decided_by ?? "-" },
              ]}
            />
          </Card>
          <Card title="Account">
            <Facts
              items={[
                { label: "Name", value: data.account.name, mono: true },
                { label: "Status", value: <AccountStatusPill status={data.account.status} /> },
                { label: "Workspaces", value: data.workspaces.map((w) => w.name).join(", ") || "-" },
              ]}
            />
          </Card>
          <Card flush title="Recent jobs" description="Metadata only.">
            <DataTable
              aria-label="Recent jobs"
              columns={jobColumns}
              rows={data.jobs}
              rowKey={(r) => r.id}
              defaultSort={{ id: "created", desc: true }}
              empty={<EmptyState kind="no-data" compact title="No jobs" />}
            />
          </Card>
          <p className="text-xs text-muted">This view was recorded in the account&apos;s audit log.</p>
          <p className="text-xs text-muted">
            While the grant is active, the account&apos;s read-only APIs accept the development token{" "}
            <span className="font-mono break-all">
              devsupport:{data.access.requested_by}@{data.access.id}
            </span>{" "}
            (add <span className="font-mono">/&lt;workspace&gt;</span> to call from a workspace). Every call is recorded in the account&apos;s audit log as
            support:{data.access.requested_by}, with the grant id.
          </p>
        </div>
      ) : null}
    </SlideOver>
  );
}
