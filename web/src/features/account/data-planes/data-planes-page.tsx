"use client";

import { Server } from "lucide-react";
import { Card, PageBody, PageHeader, ProgressBar, StatTile } from "@/components/kit";
import { formatCount } from "@/lib/format";
import { DATA_PLANES_POLL_MS, useAccountSummary, useDataPlanes } from "../queries";
import { AgentsTable } from "./agents-table";
import { RegistrationsSection } from "./registrations/registrations-section";

const MODE_LABEL = { saas: "SaaS", hybrid: "Hybrid", byoc: "BYOC" } as const;

const MODE_HINT = {
  saas: "Every plane runs in the platform account.",
  hybrid: "Data plane in the customer's account; no table data leaves it.",
  byoc: "A dedicated deployment of every plane in the customer's account.",
} as const;

/** /account/data-planes: deployment mode and connected agents, refreshed while the tab is visible. */
export function DataPlanesPage() {
  const planes = useDataPlanes();
  const agents = planes.data?.agents;
  const total = (pick: (a: NonNullable<typeof agents>[number]) => number) => (agents ?? []).reduce((n, a) => n + pick(a), 0);
  const sum = (pick: (a: NonNullable<typeof agents>[number]) => number) => formatCount(total(pick));
  const running = total((a) => a.running_jobs);
  const slots = running + total((a) => a.free_slots);
  const loading = planes.isPending;
  const summary = useAccountSummary();

  return (
    <PageBody>
      <PageHeader
        title="Data planes"
        icon={Server}
        description={`Where jobs run, and the agents connected to the control plane. Refreshes every ${DATA_PLANES_POLL_MS / 1000} s while this tab is visible.`}
      />
      <div className="grid grid-cols-2 gap-3 pb-4 lg:grid-cols-4">
        <StatTile
          label="Deployment mode"
          loading={loading}
          value={planes.data ? MODE_LABEL[planes.data.deployment_mode] : "-"}
          hint={planes.data ? MODE_HINT[planes.data.deployment_mode] : undefined}
        />
        <StatTile label="Connected agents" loading={loading} value={formatCount(agents?.length ?? 0)} />
        <StatTile label="Free slots" loading={loading} value={sum((a) => a.free_slots)} />
        <StatTile
          label="Running jobs"
          loading={loading}
          value={sum((a) => a.running_jobs)}
          hint={slots > 0 ? `${Math.round((running / slots) * 100)} % of ${formatCount(slots)} slots busy` : undefined}
          trend={slots > 0 ? <ProgressBar aria-label="Busy job slots" value={running} max={slots} /> : null}
        />
      </div>
      <Card title="Agents" description="One row per open agent stream; the id is the CN of its client certificate." flush>
        <AgentsTable agents={agents} error={planes.error} onRetry={() => void planes.refetch()} now={planes.dataUpdatedAt} />
      </Card>
      <RegistrationsSection mode={summary.data?.deployment_mode ?? planes.data?.deployment_mode} />
    </PageBody>
  );
}
