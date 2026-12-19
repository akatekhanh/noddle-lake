"use client";

import { Cpu, Trash2 } from "lucide-react";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { PageBody, PageHeader, Skeleton, TabPanel, Tabs, useRecordRecent } from "@/components/kit";
import { CopyId, GatedButton, PrincipalChip, RelativeTime } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { ComputeHealthPanel } from "@/features/insights";
import { QueryFailure } from "@/features/catalog/shared/query-state";
import { useDetailTab } from "@/features/catalog/shared/use-detail-tab";
import { AclPanel } from "@/features/permissions/acl/acl-panel";
import { canStart, canStop, computeAccess, KIND_LABEL, PLACEMENT_LABEL, RUN_MODE_LABEL } from "../model";
import { useCompute, useComputeAcl } from "../queries";
import { ComputeStatePill } from "../shared/compute-state";
import { EngineBadge } from "../shared/engine-badge";
import { StartStopButton } from "../shared/start-stop";
import { ConnectionTab } from "./connection-tab";
import { DeleteComputeDialog } from "./delete-compute-dialog";
import { OverviewTab } from "./overview-tab";
import { QueriesTab } from "./queries-tab";

const TABS = ["overview", "queries", "connection", "health", "permissions"] as const;

/**
 * /w/<workspace>/compute/<id>: one compute - state with start / stop,
 * Overview (configuration, settings for CAN_MANAGE), Query history (its
 * statements from listQueryHistory), Connection (attached
 * computes), Health (the insights ComputeHealthPanel, CAN_MONITOR) and
 * Permissions (?tab=), delete for its owner. What the caller may do comes
 * from Compute.caller_level; the server checks every call regardless.
 */
export function ComputeDetail({ id }: { id: string }) {
  const compute = useCompute(id);
  const { acl, writer } = useComputeAcl(id);
  const { root } = useWorkspaceRoute();
  const router = useRouter();
  const [tab, setTab] = useDetailTab(TABS, "overview");
  const [deleting, setDeleting] = useState(false);
  const data = compute.data;
  const { canManage, isOwner } = computeAccess(data);
  useRecordRecent(data ? { href: `${root}/compute/${encodeURIComponent(data.id)}`, label: data.name, kind: "Compute", area: "compute" } : null);
  const crumbs = [{ label: "Compute", href: `${root}/compute` }, { label: data?.name ?? id }];

  if (!data) {
    return (
      <PageBody>
        <PageHeader title="Compute" icon={Cpu} breadcrumbs={crumbs} />
        {compute.error ? (
          <QueryFailure error={compute.error} onRetry={() => void compute.refetch()} what="compute" privilege="CAN_USE" securable="this compute" />
        ) : (
          <Skeleton className="h-24 w-full" />
        )}
      </PageBody>
    );
  }

  const attached = data.run_mode === "attached";
  const items = [
    { value: "overview", label: "Overview" },
    { value: "queries", label: data.kind === "sql_warehouse" ? "Query history" : "Statements" },
    ...(attached ? [{ value: "connection", label: "Connection" }] : []),
    { value: "health", label: "Health" },
    { value: "permissions", label: "Permissions" },
  ];
  const active = tab === "connection" && !attached ? "overview" : tab;

  return (
    <PageBody>
      <PageHeader
        title={data.name}
        icon={Cpu}
        breadcrumbs={crumbs}
        badges={<ComputeStatePill compute={data} size="md" />}
        facts={[
          { label: "Engine", value: <EngineBadge engine={data.engine} /> },
          { label: "Kind", value: KIND_LABEL[data.kind] },
          { label: "Mode", value: attached ? RUN_MODE_LABEL.attached : `${RUN_MODE_LABEL.managed}, ${PLACEMENT_LABEL[data.placement].toLowerCase()}` },
          { label: "Jobs", value: `${data.running_jobs ?? 0} running, ${data.queued_jobs ?? 0} queued` },
          { label: "Heartbeat", value: <RelativeTime ms={data.last_heartbeat_at} fallback="never" />, hidden: !attached },
          { label: "Owner", value: <PrincipalChip name={data.owner} /> },
          { label: "Id", value: <CopyId value={data.id} short={8} label="Copy compute id" /> },
        ]}
        actions={
          <>
            {canStart(data) || canStop(data) ? (
              canManage ? (
                <StartStopButton compute={data} size="md" />
              ) : (
                <GatedButton allowed={false} reason="Starting and stopping need CAN_MANAGE on this compute.">
                  {canStart(data) ? "Start" : "Stop"}
                </GatedButton>
              )
            ) : null}
            <GatedButton allowed={isOwner} reason="Only the owner of this compute can delete it." icon={Trash2} onClick={() => setDeleting(true)}>
              Delete
            </GatedButton>
          </>
        }
      />
      {data.state === "error" && data.state_message ? (
        <p role="status" className="mb-3 rounded-md border border-destructive/40 bg-destructive/5 px-3 py-2 text-xs text-foreground">
          {data.state_message}
        </p>
      ) : null}
      <Tabs aria-label="Compute sections" value={active} onValueChange={setTab} items={items}>
        <TabPanel value="overview">
          <OverviewTab compute={data} canManage={canManage} />
        </TabPanel>
        <TabPanel value="queries">
          <QueriesTab compute={data} />
        </TabPanel>
        {attached ? (
          <TabPanel value="connection">
            <ConnectionTab compute={data} isOwner={isOwner} />
          </TabPanel>
        ) : null}
        <TabPanel value="health">
          <ComputeHealthPanel computeId={data.id} computeName={data.name} />
        </TabPanel>
        <TabPanel value="permissions">
          <AclPanel type="compute" objectLabel={`compute ${data.name}`} owner={data.owner} acl={acl} writer={writer} />
        </TabPanel>
      </Tabs>
      <DeleteComputeDialog compute={data} open={deleting} onOpenChange={setDeleting} onDeleted={() => router.push(`${root}/compute`)} />
    </PageBody>
  );
}
