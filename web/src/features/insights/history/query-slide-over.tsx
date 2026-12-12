"use client";

import { FileSearch } from "lucide-react";
import { useState, type ReactNode } from "react";
import { Button, Card, Chip, EmptyState, ErrorBanner, SlideOver, StatusPill, Skeleton } from "@/components/kit";
import type { QueryHistoryEntry } from "@/lib/api/endpoints/insights";
import { isApiError } from "@/lib/api/errors";
import { formatCount, formatDuration, formatTimestamp } from "@/lib/format";
import { formatBytes } from "../format";
import { SOURCE_LABEL } from "../model";
import { useStatementProfile } from "../queries";
import { ProfileView } from "./profile-view";

function Facts({ entry }: { entry: QueryHistoryEntry }) {
  const facts: [string, ReactNode, boolean?][] = [
    ["Status", <StatusPill key="status" status={entry.status} />],
    ["Principal", entry.principal],
    ["Compute", entry.compute_name ?? entry.compute_id],
    ["Source", entry.source ? SOURCE_LABEL[entry.source] : "-"],
    ["Kind", entry.statement_kind ?? "-", true],
    ["Started", formatTimestamp(entry.started_at)],
    ["Duration", formatDuration(entry.duration_ms)],
    ["Rows", entry.rows === null || entry.rows === undefined ? "-" : formatCount(entry.rows)],
    ["Bytes read", formatBytes(entry.bytes_read)],
    ...(entry.error_class ? ([["Error class", entry.error_class, true]] as [string, ReactNode, boolean][]) : []),
    ["Statement id", entry.statement_id, true],
  ];
  return (
    <dl className="grid grid-cols-1 gap-x-6 gap-y-2 rounded-lg border border-border px-4 py-3 sm:grid-cols-[max-content_1fr]">
      {facts.map(([label, value, mono]) => (
        <div key={label} className="contents">
          <dt className="text-xs text-muted">{label}</dt>
          <dd className={mono ? "font-mono text-xs break-all text-foreground" : "text-[13px] text-foreground"}>{value}</dd>
        </div>
      ))}
      <div className="flex flex-wrap gap-1 sm:col-span-2">
        {(entry.tables ?? []).map((table) => (
          <Chip key={table} mono>
            {table}
          </Chip>
        ))}
        {entry.tables?.length ? null : <span className="text-xs text-muted">No tables read.</span>}
      </div>
    </dl>
  );
}

function Profile({ entry }: { entry: QueryHistoryEntry }) {
  const [requested, setRequested] = useState(false);
  const running = entry.status === "running";
  const profile = useStatementProfile(entry.statement_id, requested && !running);
  const denied = isApiError(profile.error) && profile.error.code === "PERMISSION_DENIED";

  let body: ReactNode;
  if (running) body = <p className="text-xs text-muted">The text and profile are available once the statement finishes.</p>;
  else if (!requested)
    body = (
      <Button icon={FileSearch} onClick={() => setRequested(true)}>
        Profile
      </Button>
    );
  else if (profile.isPending)
    body = (
      <div aria-busy className="flex flex-col gap-2">
        <Skeleton className="h-16 w-full" />
        <Skeleton className="h-24 w-full" />
      </div>
    );
  else if (denied)
    body = (
      <EmptyState
        kind="no-permission"
        compact
        title="No access to this profile"
        description={`Only the statement's author and CAN_MONITOR holders of ${entry.compute_name ?? "its compute"} see its text and profile.`}
      />
    );
  else if (profile.error) body = <ErrorBanner error={profile.error} onRetry={() => void profile.refetch()} />;
  else body = <ProfileView profile={profile.data!} />;

  return (
    <Card
      title="Text and profile"
      description="Kept in the data plane. Your browser fetches them straight from the query gateway; the control plane never sees them."
    >
      {body}
    </Card>
  );
}

type Props = { entry: QueryHistoryEntry | null; onClose: () => void };

/** One history entry: the M1 record, and on request its text and profile (M2). */
export function QuerySlideOver({ entry, onClose }: Props) {
  return (
    <SlideOver
      open={entry !== null}
      onOpenChange={(open) => !open && onClose()}
      title={entry ? `${entry.statement_kind ?? "Statement"} by ${entry.principal}` : ""}
      subtitle={entry ? `${entry.compute_name ?? "compute"} - ${formatTimestamp(entry.started_at)}` : undefined}
      expandable
    >
      {entry ? (
        <div className="flex flex-col gap-4">
          <Facts entry={entry} />
          <Profile key={entry.statement_id} entry={entry} />
        </div>
      ) : null}
    </SlideOver>
  );
}
