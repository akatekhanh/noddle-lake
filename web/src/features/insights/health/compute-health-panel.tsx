"use client";

import { EmptyState, ErrorBanner, Skeleton, StatTile, StatusPill } from "@/components/kit";
import type { ComputeHealth } from "@/lib/api/endpoints/insights";
import { isApiError } from "@/lib/api/errors";
import { formatCount, formatRelative } from "@/lib/format";
import { formatBytes, formatPercent } from "../format";
import { useComputeHealth } from "../queries";
import { Sparkline, type SparkPoint } from "./sparkline";
import { StateTimeline } from "./state-timeline";

// Compute health (business-spec insights.compute_health, AC-INS-02): state
// and its timeline, running and queued jobs, worker CPU, memory and spill,
// failures and restarts, and the agents' last heartbeats. M1, read from the
// control plane (getComputeHealth, CAN_MONITOR). Mountable anywhere inside
// the workspace console, e.g. on a compute's detail page.

const STATE_STATUS: Record<ComputeHealth["state"], { status: string; label: string }> = {
  running: { status: "ready", label: "Running" },
  starting: { status: "provisioning", label: "Starting" },
  stopping: { status: "provisioning", label: "Stopping" },
  stopped: { status: "cancelled", label: "Stopped" },
  error: { status: "failed", label: "Error" },
};

function series(health: ComputeHealth, pick: (s: NonNullable<ComputeHealth["samples"]>[number]) => number | undefined): SparkPoint[] {
  return (health.samples ?? [])
    .flatMap((s) => {
      const value = pick(s);
      return value === undefined ? [] : [{ at: s.at, value }];
    })
    .sort((a, b) => a.at - b.at);
}

function Agents({ health, now }: { health: ComputeHealth; now: number }) {
  const agents = health.agents ?? [];
  if (agents.length === 0) return <p className="text-xs text-muted">No agent reports for this compute.</p>;
  return (
    <ul aria-label="Agents" className="flex flex-col gap-1">
      {agents.map((agent) => (
        <li key={agent.id} className="flex flex-wrap items-center gap-2 text-xs">
          <span className="font-mono text-ink">{agent.id}</span>
          <StatusPill status={agent.connected === false ? "disconnected" : "connected"} label={agent.connected === false ? "Disconnected" : "Connected"} />
          <span className="text-muted">last heartbeat {formatRelative(agent.last_heartbeat_at, now)}</span>
        </li>
      ))}
    </ul>
  );
}

export function HealthView({ health, windowMinutes, now }: { health: ComputeHealth; windowMinutes: number; now: number }) {
  const state = STATE_STATUS[health.state];
  return (
    <div className="flex flex-col gap-4">
      <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <StatTile label="State" value={<StatusPill status={state.status} label={state.label} size="md" />} />
        <StatTile label="Running jobs" value={formatCount(health.running_jobs ?? 0)} hint={`${formatCount(health.queued_jobs ?? 0)} queued`} />
        <StatTile label="Failures" value={formatCount(health.failures ?? 0)} hint={`${formatCount(health.restarts ?? 0)} restarts`} />
        <StatTile label="Agents" value={formatCount((health.agents ?? []).filter((a) => a.connected !== false).length)} hint="connected" />
      </div>
      <section aria-label="State over time" className="flex flex-col gap-1.5">
        <h3 className="text-xs font-semibold text-ink">State</h3>
        <StateTimeline timeline={health.timeline} from={now - windowMinutes * 60_000} to={now} />
      </section>
      <section aria-label="Worker samples" className="grid gap-4 sm:grid-cols-3">
        <Sparkline label="Queued jobs" points={series(health, (s) => s.queued)} format={(v) => formatCount(Math.round(v))} />
        <Sparkline label="Worker CPU" points={series(health, (s) => s.cpu_pct)} format={formatPercent} max={100} />
        <Sparkline label="Worker memory" points={series(health, (s) => s.memory_bytes)} format={formatBytes} />
      </section>
      {(health.samples ?? []).some((s) => (s.spill_bytes ?? 0) > 0) ? (
        <p className="text-xs text-foreground">
          Spilled to disk: {formatBytes(Math.max(...(health.samples ?? []).map((s) => s.spill_bytes ?? 0)))} at the peak sample.
        </p>
      ) : null}
      <section aria-label="Agent heartbeats" className="flex flex-col gap-1.5">
        <h3 className="text-xs font-semibold text-ink">Agents</h3>
        <Agents health={health} now={now} />
      </section>
    </div>
  );
}

type Props = { computeId: string; computeName?: string; windowMinutes?: number };

/** Loads and shows one compute's health; explains CAN_MONITOR when refused. */
export function ComputeHealthPanel({ computeId, computeName, windowMinutes = 60 }: Props) {
  const health = useComputeHealth(computeId, windowMinutes);
  if (health.isPending) {
    return (
      <div aria-busy className="flex flex-col gap-2">
        <Skeleton className="h-16 w-full" />
        <Skeleton className="h-11 w-full" />
      </div>
    );
  }
  if (health.error) {
    if (isApiError(health.error) && health.error.code === "PERMISSION_DENIED") {
      return (
        <EmptyState
          kind="no-permission"
          compact
          title="No access to health"
          description={`You need CAN_MONITOR on ${computeName ?? "this compute"} to see its health.`}
        />
      );
    }
    return <ErrorBanner error={health.error} onRetry={() => void health.refetch()} />;
  }
  return <HealthView health={health.data} windowMinutes={windowMinutes} now={health.dataUpdatedAt} />;
}
