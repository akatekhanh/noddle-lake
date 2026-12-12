"use client";

import { ServerCog } from "lucide-react";
import { Card, DataTable, EmptyState, PageBody, PageHeader, StatTile, StatusPill, TabPanel, Tabs, type Column } from "@/components/kit";
import type { Fleet, FleetAgent, FleetPlane } from "@/lib/api/endpoints/platform-ops";
import { formatRelative, formatTimestamp } from "@/lib/format";
import { useUrlState } from "@/lib/url-state";
import { useFleet } from "../ops-queries";
import { FleetAccounts } from "./fleet-accounts";
import { FleetReleases } from "./fleet-releases";

const TABS = [
  { value: "planes", label: "Data planes" },
  { value: "accounts", label: "Accounts" },
  { value: "releases", label: "Releases" },
];

type AgentRow = FleetAgent & { plane: FleetPlane; accountName: string | null };

/** /platform/fleet: managed data planes and byoc deployments, releases by channel and ring, maintenance windows, feature flags. */
export function PlatformFleetPage() {
  const { get, patch } = useUrlState();
  const tab = TABS.some((t) => t.value === get("tab")) ? get("tab")! : "planes";
  const fleet = useFleet();
  return (
    <PageBody>
      <PageHeader
        title="Fleet"
        icon={ServerCog}
        description="Data-plane agents with their version and last contact, BYOC deployments as they report in, release records by channel and ring, and each account's ring, maintenance window and feature flags. Releases are records: nothing is pushed from here yet."
      />
      <Summary fleet={fleet.data} />
      <Tabs aria-label="Fleet views" value={tab} onValueChange={(next) => patch({ tab: next === "planes" ? null : next }, "push")} items={TABS}>
        <TabPanel value="planes">
          <Planes fleet={fleet.data} error={fleet.error} onRetry={() => void fleet.refetch()} now={fleet.dataUpdatedAt} />
        </TabPanel>
        <TabPanel value="accounts">
          <FleetAccounts fleet={fleet.data} error={fleet.error} onRetry={() => void fleet.refetch()} now={fleet.dataUpdatedAt} />
        </TabPanel>
        <TabPanel value="releases">
          <FleetReleases fleet={fleet.data} error={fleet.error} onRetry={() => void fleet.refetch()} />
        </TabPanel>
      </Tabs>
    </PageBody>
  );
}

function Summary({ fleet }: { fleet: Fleet | undefined }) {
  const agents = fleet?.data_planes.flatMap((p) => p.agents.filter((a) => !a.revoked)) ?? [];
  const byoc = fleet?.accounts.filter((a) => a.account.deployment_mode === "byoc") ?? [];
  const general = fleet?.releases.find((r) => r.ring === "general" && r.channel === "stable");
  return (
    <div className="mb-4 grid grid-cols-2 gap-3 lg:grid-cols-4">
      <StatTile label="Data planes" value={fleet?.data_planes.length ?? ""} loading={!fleet} />
      <StatTile label="Agents connected" value={`${agents.filter((a) => a.connected).length} / ${agents.length}`} loading={!fleet} />
      <StatTile label="BYOC deployments" value={byoc.length} loading={!fleet} />
      <StatTile label="Stable release" value={general?.version ?? "-"} loading={!fleet} />
    </div>
  );
}

function Planes({ fleet, error, onRetry, now }: { fleet: Fleet | undefined; error: unknown; onRetry: () => void; now: number }) {
  const names = new Map((fleet?.accounts ?? []).map((a) => [a.account.id, a.account.name]));
  const rows: AgentRow[] | undefined = fleet?.data_planes.flatMap((plane) =>
    plane.agents.map((a) => ({ ...a, plane, accountName: plane.account_id ? (names.get(plane.account_id) ?? plane.account_id) : null })),
  );
  const columns: Column<AgentRow>[] = [
    { id: "agent", header: "Agent", flex: true, cell: (r) => <span className="font-mono text-xs break-all">{r.identity}</span>, sortValue: (r) => r.identity },
    { id: "plane", header: "Data plane", cell: (r) => `${r.plane.name} (${r.plane.kind})`, sortValue: (r) => r.plane.name },
    { id: "account", header: "Account", hideBelow: "sm", cell: (r) => r.accountName ?? "Shared", sortValue: (r) => r.accountName ?? "" },
    {
      id: "health",
      header: "Health",
      cell: (r) => <StatusPill status={r.revoked ? "revoked" : r.connected ? "connected" : "disconnected"} label={r.revoked ? "Revoked" : r.connected ? "Connected" : "Not connected"} />,
      sortValue: (r) => (r.connected ? 0 : 1),
    },
    { id: "version", header: "Version", hideBelow: "md", cell: (r) => r.version ?? "-", sortValue: (r) => r.version ?? "" },
    {
      id: "seen",
      header: "Last seen",
      numeric: true,
      cell: (r) => (r.last_seen_at === null ? "never" : now > 0 ? <span title={formatTimestamp(r.last_seen_at)}>{formatRelative(r.last_seen_at, now)}</span> : formatTimestamp(r.last_seen_at)),
      sortValue: (r) => r.last_seen_at ?? 0,
    },
    { id: "jobs", header: "Running jobs", numeric: true, hideBelow: "md", cell: (r) => r.running_jobs ?? "-", sortValue: (r) => r.running_jobs ?? 0 },
  ];
  return (
    <Card flush title="Agents" description="Connected means connected to this metastore now; last seen and version stay from the agent's last snapshot after it disconnects.">
      <DataTable
        aria-label="Data-plane agents"
        columns={columns}
        rows={rows}
        rowKey={(r) => `${r.plane.id}:${r.identity}`}
        error={error}
        onRetry={onRetry}
        defaultSort={{ id: "plane", desc: false }}
        empty={<EmptyState kind="no-data" title="No data-plane agents" description="Managed planes come from LAKE_MANAGED_AGENTS; hybrid accounts register their own." />}
      />
    </Card>
  );
}
