"use client";

import { Card, DataTable, EmptyState, StatusPill, type Column } from "@/components/kit";
import { RelativeTime } from "@/components/patterns";
import type { AuditEvent } from "@/lib/api/types";
import { outcomeOf } from "./filters";
import { formatEventTime, principalFlags, principalLabel } from "./format";

type Props = {
  rows: AuditEvent[] | undefined;
  error: unknown;
  onRetry: () => void;
  onOpen: (event: AuditEvent) => void;
  filtered: boolean;
  /** Event open in the slide-over (highlighted). */
  activeId?: string | null;
  /** Account listing: names the calling workspace; absent hides the column. */
  workspaceName?: (id: string) => string;
};

/** Outcome by icon and label first, then the status code. */
export function OutcomeCell({ event }: { event: AuditEvent }) {
  const success = outcomeOf(event.status_code) === "success";
  return (
    <div>
      <div className="flex items-center gap-1.5">
        <StatusPill status={success ? "succeeded" : "failed"} label={success ? "Success" : "Failure"} />
        <span className="text-xs text-muted tabular-nums">{event.status_code}</span>
      </div>
      {event.error_code ? <div className="mt-0.5 font-mono text-[11px] text-muted">{event.error_code}</div> : null}
    </div>
  );
}

function columns(workspaceName?: (id: string) => string): Column<AuditEvent>[] {
  const list: Column<AuditEvent>[] = [
    {
      id: "time",
      header: "Time",
      cell: (event) => (
        <div className="flex flex-col">
          <span className="tabular-nums">{formatEventTime(event.event_time)}</span>
          <RelativeTime ms={event.event_time} className="text-[11px] text-muted tabular-nums" />
        </div>
      ),
    },
    {
      id: "principal",
      header: "Principal",
      cell: (event) => (
        <span className={event.principal ? "font-medium text-ink" : "text-muted italic"}>{principalLabel(event)}</span>
      ),
      flags: principalFlags,
    },
    {
      id: "action",
      header: "Action",
      flex: true,
      cell: (event) => (
        <div className="min-w-0">
          <span className="font-medium text-ink">{event.action}</span> <span className="text-xs text-muted">{event.service}</span>
          <div className="font-mono text-[11px] break-all text-muted">
            {event.method} {event.path}
          </div>
        </div>
      ),
    },
  ];
  if (workspaceName) {
    list.push({
      id: "workspace",
      header: "Workspace",
      hideBelow: "md",
      cell: (event) => (event.workspace_id ? workspaceName(event.workspace_id) : <span className="text-muted">-</span>),
    });
  }
  list.push(
    { id: "outcome", header: "Outcome", cell: (event) => <OutcomeCell event={event} /> },
    {
      id: "source",
      header: "Source",
      hideBelow: "md",
      cell: (event) => <span className="font-mono text-xs">{event.source_address ?? "-"}</span>,
    },
  );
  return list;
}

/** One page of audit events, newest first as the API returns them (six columns at most). */
export function AuditTable({ rows, error, onRetry, onOpen, filtered, workspaceName, activeId = null }: Props) {
  const failures = rows?.filter((event) => outcomeOf(event.status_code) !== "success").length ?? 0;
  const principals = rows ? new Set(rows.map((event) => event.principal ?? "")).size : 0;
  return (
    <Card
      flush
      footer={
        rows && rows.length > 0 ? (
          <p className="text-xs text-muted tabular-nums">
            This page: {rows.length} events, {failures} {failures === 1 ? "failure" : "failures"}, {principals} {principals === 1 ? "principal" : "principals"}
          </p>
        ) : undefined
      }
    >
      <DataTable
        aria-label="Audit events"
        urlPrefix="a_"
        columns={columns(workspaceName)}
        rows={rows}
        rowKey={(event) => event.event_id}
        error={error}
        onRetry={onRetry}
        onRowClick={onOpen}
        activeKey={activeId}
        density="compact"
        empty={
          filtered ? (
            <EmptyState kind="no-matches" description="No event matches these filters. Widen the time window or clear a filter." />
          ) : (
            <EmptyState kind="no-data" title="No events in this window" description="Every API call is recorded here; pick a longer time window." />
          )
        }
      />
    </Card>
  );
}
