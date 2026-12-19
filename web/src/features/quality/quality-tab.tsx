"use client";

import { Pencil, Plus, RefreshCw, Trash2 } from "lucide-react";
import Link from "next/link";
import { useState } from "react";
import { Card, ConfirmDialog, EmptyState, ErrorBanner, KeyValueList, Skeleton, StatusPill, useToast } from "@/components/kit";
import { GatedButton, PrincipalChip, RelativeTime } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { useCatalogHref } from "@/features/catalog/use-catalog-href";
import type { Access } from "@/features/permissions/use-access";
import { describeCron, parseCron } from "@/features/workflows/cron";
import type { QualityMonitor } from "@/lib/api/endpoints/quality";
import { isApiError } from "@/lib/api/errors";
import type { TableInfo } from "@/lib/api/types";
import { describeMode } from "./form-model";
import { MetricsPanel } from "./metrics-panel";
import { MonitorForm } from "./monitor-form";
import { useDeleteQualityMonitor, useQualityMonitor, useRunQualityRefresh } from "./queries";
import { RefreshHistory } from "./refresh-history";

// A table's Quality tab (business-spec quality_monitors): no monitor -> an
// empty state with "Create monitor"; a monitor -> its summary, actions,
// metric charts and refresh history. Every action the caller may not take
// is shown disabled with the reason (architecture.yaml#web_app.access_cues):
// MANAGE on the table for create, edit, delete and refresh; refreshes also
// run only from the monitor's workspace and one at a time.

type Props = { table: TableInfo; fullName: string; access: Access; system: boolean };

/** Why the caller may not change the monitor, or "" when they may. */
export function manageReason(access: Access, system: boolean): string {
  if (system) return "System tables are not monitored; monitor a table of a managed catalog.";
  if (access.loading) return "Checking your access...";
  if (access.can.manage) return "";
  const missing = access.missing("MANAGE") ?? "Needs MANAGE on the table.";
  return `${missing}${access.known && !missing.includes("Ask") ? ` ${access.ask}` : ""}`.trim();
}

/** Why "Refresh now" is disabled, or "" when it is not. */
export function refreshReason(monitor: QualityMonitor, manage: string, workspaceId: string): string {
  if (manage) return manage;
  if (monitor.workspace_id !== workspaceId) return "Refreshes run in the monitor's workspace; open this table from that workspace to refresh it.";
  const state = monitor.latest_refresh?.state;
  if (state === "pending" || state === "running") return "A refresh is already running; wait for it to finish.";
  return "";
}

function TableLink({ fullName }: { fullName: string }) {
  const href = useCatalogHref();
  const [c, s, t] = fullName.split(".");
  if (!c || !s || !t) return <span className="font-mono text-xs">{fullName}</span>;
  return (
    <Link href={href(c, s, t)} className="font-mono text-xs text-accent hover:underline">
      {fullName}
    </Link>
  );
}

function scheduleText(monitor: QualityMonitor): string {
  const s = monitor.definition.schedule;
  if (!s) return "None - refreshed by hand";
  const parsed = parseCron(s.cron);
  const words = parsed.ok ? describeCron(parsed.spec, s.timezone) : s.cron;
  return s.paused ? `${words}, paused` : words;
}

function Summary({ table, monitor, fullName, manage }: { table: TableInfo; monitor: QualityMonitor; fullName: string; manage: string }) {
  const { workspace } = useWorkspaceRoute();
  const run = useRunQualityRefresh(fullName);
  const remove = useDeleteQualityMonitor(fullName);
  const { toast } = useToast();
  const [confirm, setConfirm] = useState(false);
  const [editing, setEditing] = useState(0);
  const reason = refreshReason(monitor, manage, workspace.id);
  const latest = monitor.latest_refresh;
  const runFailure = run.error && isApiError(run.error) && run.error.code === "FAILED_PRECONDITION" ? run.error.detail : null;
  return (
    <Card
      title="Quality monitor"
      description={describeMode(monitor.definition)}
      actions={
        <>
          <GatedButton allowed={reason === ""} reason={reason} icon={RefreshCw} loading={run.isPending} onClick={() => run.mutate(undefined, { onSuccess: () => toast({ title: "Refresh queued." }) })}>
            Refresh now
          </GatedButton>
          <GatedButton allowed={manage === ""} reason={manage} icon={Pencil} onClick={() => setEditing((n) => n + 1)}>
            Edit
          </GatedButton>
          <GatedButton allowed={manage === ""} reason={manage} icon={Trash2} variant="ghost" onClick={() => setConfirm(true)}>
            Delete
          </GatedButton>
        </>
      }
    >
      <KeyValueList
        columns={2}
        items={[
          { label: "Profile metrics", value: <TableLink fullName={monitor.profile_metrics_table_name} /> },
          { label: "Drift metrics", value: <TableLink fullName={monitor.drift_metrics_table_name} /> },
          { label: "Owner", value: <PrincipalChip name={monitor.owner} /> },
          { label: "Schedule", value: scheduleText(monitor) },
          { label: "Next refresh", value: <RelativeTime ms={monitor.next_refresh_at ?? null} fallback="Not scheduled" /> },
          { label: "Latest refresh", value: latest ? <StatusPill status={latest.state} /> : "None yet" },
          { label: "Slices", value: (monitor.definition.slicing_exprs ?? []).join(", ") || "Whole table only" },
          { label: "Baseline", value: monitor.definition.baseline_table_name ? <TableLink fullName={monitor.definition.baseline_table_name} /> : "None" },
        ]}
      />
      {runFailure ? (
        <p className="mt-3 text-xs text-foreground">{runFailure}</p>
      ) : run.error ? (
        <div className="mt-3">
          <ErrorBanner error={run.error} onDismiss={() => run.reset()} />
        </div>
      ) : null}
      <ConfirmDialog
        open={confirm}
        onOpenChange={setConfirm}
        title="Delete the quality monitor?"
        description={`Its definition and refresh history go. The metric tables ${monitor.profile_metrics_table_name} and ${monitor.drift_metrics_table_name} are kept; drop them from the catalog if no one needs them.`}
        confirmLabel="Delete monitor"
        tone="destructive"
        pending={remove.isPending}
        error={remove.error}
        onConfirm={() =>
          remove.mutate(undefined, {
            onSuccess: () => {
              setConfirm(false);
              toast({ title: "Monitor deleted." });
            },
          })
        }
      />
      {editing > 0 ? <EditPanel key={editing} table={table} monitor={monitor} fullName={fullName} /> : null}
    </Card>
  );
}

function EditPanel({ table, monitor, fullName }: { table: TableInfo; monitor: QualityMonitor; fullName: string }) {
  const [open, setOpen] = useState(true);
  return <MonitorForm table={table} fullName={fullName} monitor={monitor} open={open} onOpenChange={setOpen} />;
}

export function QualityTab({ table, fullName, access, system }: Props) {
  const monitor = useQualityMonitor(fullName, !system);
  const [creating, setCreating] = useState(0);
  const manage = manageReason(access, system);
  if (system) {
    return <EmptyState kind="no-data" compact title="No quality monitors on system tables" description="System tables are written by the platform; monitor a table of a managed catalog." />;
  }
  if (monitor.isPending) return <Skeleton className="h-40 w-full" />;
  if (monitor.error) return <ErrorBanner error={monitor.error} onRetry={() => void monitor.refetch()} />;
  if (!monitor.data) {
    return (
      <>
        <EmptyState
          kind="no-data"
          title="No quality monitor"
          description="A monitor profiles this table's columns per time window and slice and tracks drift against the previous window or a baseline table. Its metrics go to two tables you own in a schema you choose (CREATE TABLE on it)."
          action={
            <GatedButton allowed={manage === ""} reason={manage} icon={Plus} variant="primary" onClick={() => setCreating((n) => n + 1)}>
              Create monitor
            </GatedButton>
          }
        />
        {creating > 0 ? <CreatePanel key={creating} table={table} fullName={fullName} /> : null}
      </>
    );
  }
  return (
    <div className="flex flex-col gap-4">
      <Summary table={table} monitor={monitor.data} fullName={fullName} manage={manage} />
      <MetricsPanel monitor={monitor.data} />
      <RefreshHistory table={fullName} />
    </div>
  );
}

function CreatePanel({ table, fullName }: { table: TableInfo; fullName: string }) {
  const [open, setOpen] = useState(true);
  return <MonitorForm table={table} fullName={fullName} monitor={null} open={open} onOpenChange={setOpen} />;
}
