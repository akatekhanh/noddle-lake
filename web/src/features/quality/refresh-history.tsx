"use client";

import Link from "next/link";
import { Card, DataTable, EmptyState, StatusPill, type Column } from "@/components/kit";
import { RelativeTime } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { QualityMonitorRefresh } from "@/lib/api/endpoints/quality";
import { useQualityRefreshes } from "./queries";

// A monitor's refresh history (listQualityMonitorRefreshes): state from its
// jobs, trigger, times and the first failed job's error; each job opens in
// the Jobs page's run slide-over.

function JobLinks({ refresh, root }: { refresh: QualityMonitorRefresh; root: string }) {
  return (
    <span className="flex flex-wrap gap-2">
      {refresh.jobs.map((j) => (
        <Link key={j.job_id} href={`${root}/jobs?run=${encodeURIComponent(j.job_id)}`} className="text-xs text-accent hover:underline">
          {j.part}
        </Link>
      ))}
    </span>
  );
}

export function RefreshHistory({ table }: { table: string }) {
  const refreshes = useQualityRefreshes(table);
  const { root } = useWorkspaceRoute();
  const columns: Column<QualityMonitorRefresh>[] = [
    { id: "state", header: "State", width: "7rem", cell: (r) => <StatusPill status={r.state} /> },
    { id: "trigger", header: "Trigger", width: "6rem", cell: (r) => (r.trigger === "schedule" ? "Schedule" : "Manual") },
    { id: "created", header: "Started", width: "8rem", sortValue: (r) => r.created_at, cell: (r) => <RelativeTime ms={r.created_at} /> },
    { id: "finished", header: "Finished", width: "8rem", cell: (r) => <RelativeTime ms={r.finished_at ?? null} /> },
    { id: "by", header: "By", width: "8rem", hideBelow: "md", cell: (r) => r.created_by },
    { id: "jobs", header: "Jobs", width: "8rem", cell: (r) => <JobLinks refresh={r} root={root} /> },
    { id: "error", header: "Error", flex: true, cell: (r) => (r.error ? <span className="text-xs text-foreground">{r.error}</span> : <span className="text-muted">-</span>) },
  ];
  return (
    <Card title="Refresh history" count={refreshes.data?.length} flush>
      <DataTable
        aria-label="Refresh history"
        density="compact"
        columns={columns}
        rows={refreshes.data}
        rowKey={(r) => r.refresh_id}
        error={refreshes.error}
        onRetry={() => void refreshes.refetch()}
        paged={false}
        urlPrefix="qr"
        empty={<EmptyState kind="no-data" compact title="No refreshes yet" description="Refresh the monitor to write its first metric windows." />}
      />
    </Card>
  );
}
