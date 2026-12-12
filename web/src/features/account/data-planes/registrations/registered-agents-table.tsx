"use client";

import { Ban } from "lucide-react";
import { Button, DataTable, EmptyState, StatusPill, type Column } from "@/components/kit";
import { formatRelative, formatTimestamp } from "@/lib/format";
import type { RegisteredAgent } from "@/lib/api/types";

type Props = {
  plane: string;
  agents: RegisteredAgent[];
  now: number;
  /** Absent for managed data planes: the platform registers and revokes their agents. */
  onRevoke?: (identity: string) => void;
};

function agentState(agent: RegisteredAgent): { status: string; label: string } {
  if (agent.revoked) return { status: "revoked", label: "Revoked" };
  return agent.connected ? { status: "connected", label: "Connected" } : { status: "disconnected", label: "Not connected" };
}

/** Registered agent identities of one data plane: connection, last heartbeat, revocation. */
export function RegisteredAgentsTable({ plane, agents, now, onRevoke }: Props) {
  const columns: Column<RegisteredAgent>[] = [
    {
      id: "identity",
      header: "Identity",
      flex: true,
      cell: (row) => <span className="font-mono text-xs font-medium break-all text-ink">{row.identity}</span>,
      sortValue: (row) => row.identity,
    },
    {
      id: "state",
      header: "State",
      cell: (row) => {
        const state = agentState(row);
        return <StatusPill status={state.status} label={state.label} />;
      },
      sortValue: (row) => agentState(row).label,
    },
    {
      id: "heartbeat",
      header: "Last heartbeat",
      cell: (row) => <span title={formatTimestamp(row.last_heartbeat_at)}>{formatRelative(row.last_heartbeat_at, now)}</span>,
      sortValue: (row) => row.last_heartbeat_at ?? 0,
      hideBelow: "sm",
    },
    ...(onRevoke
      ? [
          {
            id: "revoke",
            header: "",
            cell: (row: RegisteredAgent) =>
              row.revoked ? null : (
                <Button size="sm" variant="ghost" icon={Ban} aria-label={`Revoke ${row.identity}`} onClick={() => onRevoke(row.identity)}>
                  Revoke
                </Button>
              ),
          },
        ]
      : []),
  ];
  return (
    <DataTable
      aria-label={`Agents of ${plane}`}
      columns={columns}
      rows={agents}
      rowKey={(row) => row.identity}
      defaultSort={{ id: "identity", desc: false }}
      empty={<EmptyState compact kind="no-data" title="No agent registered" description="Add the certificate CN of the agent that serves this data plane." />}
    />
  );
}
