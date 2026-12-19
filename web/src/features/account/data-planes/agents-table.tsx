"use client";

import { Chip, DataTable, EmptyState, type Column } from "@/components/kit";
import { CopyButton, RelativeTime } from "@/components/patterns";
import { formatCount } from "@/lib/format";
import type { ConnectedAgent } from "@/lib/api/types";

/** A heartbeat older than this is flagged (agents beat every few seconds). */
const STALE_MS = 60_000;

type Props = { agents: ConnectedAgent[] | undefined; error: unknown; onRetry: () => void; now: number };

/** Connected data-plane agents: health only, never table data or job SQL. */
export function AgentsTable({ agents, error, onRetry, now }: Props) {
  const columns: Column<ConnectedAgent>[] = [
    {
      id: "agent",
      header: "Agent",
      cell: (row) => (
        <div className="flex flex-col">
          <span className="inline-flex items-center gap-0.5">
            <span className="font-mono text-xs font-medium text-ink">{row.agent_id}</span>
            <CopyButton value={row.agent_id} label={`Copy agent id ${row.agent_id}`} />
          </span>
          <span className="text-[11px] text-muted">v{row.version}</span>
        </div>
      ),
      sortValue: (row) => row.agent_id,
    },
    {
      id: "capabilities",
      header: "Capabilities",
      flex: true,
      cell: (row) => (
        <div className="flex flex-wrap gap-1">
          {row.capabilities.map((capability) => (
            <Chip key={capability} tone="outline" mono>
              {capability}
            </Chip>
          ))}
        </div>
      ),
      hideBelow: "sm",
    },
    {
      id: "connected",
      header: "Connected",
      cell: (row) => <RelativeTime ms={row.connected_at} now={now} />,
      sortValue: (row) => row.connected_at,
      hideBelow: "md",
    },
    {
      id: "heartbeat",
      header: "Heartbeat",
      cell: (row) => <RelativeTime ms={row.last_heartbeat_at} now={now} fallback="never" />,
      flags: (row) => (row.last_heartbeat_at && now - row.last_heartbeat_at > STALE_MS ? ["stale"] : []),
      sortValue: (row) => row.last_heartbeat_at ?? 0,
    },
    { id: "free", header: "Free slots", numeric: true, cell: (row) => formatCount(row.free_slots), sortValue: (row) => row.free_slots },
    { id: "running", header: "Running", numeric: true, cell: (row) => formatCount(row.running_jobs), sortValue: (row) => row.running_jobs },
  ];
  return (
    <DataTable
      aria-label="Connected agents"
      columns={columns}
      rows={agents}
      rowKey={(row) => row.agent_id}
      error={error}
      onRetry={onRetry}
      defaultSort={{ id: "agent", desc: false }}
      empty={
        <EmptyState
          kind="no-data"
          title="No agent connected"
          description="Jobs, synced tables, change feeds and serving copies wait in the queue until a data-plane agent connects over the agent stream."
        />
      }
    />
  );
}
