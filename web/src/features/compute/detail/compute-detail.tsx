"use client";

import { ChevronLeft, Cpu, Trash2 } from "lucide-react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, PageBody, PageHeader, Skeleton, TabPanel, Tabs } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { ComputeHealthPanel } from "@/features/insights";
import { QueryFailure } from "@/features/catalog/shared/query-state";
import { useDetailTab } from "@/features/catalog/shared/use-detail-tab";
import { AclPanel } from "@/features/permissions/acl/acl-panel";
import { computeAccess, KIND_LABEL, PLACEMENT_LABEL, RUN_MODE_LABEL } from "../model";
import { useCompute, useComputeAcl } from "../queries";
import { ComputeStatePill } from "../shared/compute-state";
import { EngineBadge } from "../shared/engine-badge";
import { StartStopButton } from "../shared/start-stop";
import { ConnectionTab } from "./connection-tab";
import { DeleteComputeDialog } from "./delete-compute-dialog";
import { OverviewTab } from "./overview-tab";

const TABS = ["overview", "connection", "health", "permissions"] as const;

/**
 * /w/<workspace>/compute/<id>: one compute - state with start / stop,
 * Overview (configuration, settings for CAN_MANAGE), Connection (attached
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
  const back = (
    <Link href={`${root}/compute`} className="inline-flex items-center gap-1 text-xs text-muted hover:text-foreground">
      <ChevronLeft aria-hidden className="size-3.5" />
      Compute
    </Link>
  );

  if (!data) {
    return (
      <PageBody>
        <PageHeader title="Compute" icon={Cpu} eyebrow={back} />
        {compute.error ? (
          <QueryFailure error={compute.error} onRetry={() => void compute.refetch()} what="compute" privilege="CAN_USE on the compute" />
        ) : (
          <Skeleton className="h-24 w-full" />
        )}
      </PageBody>
    );
  }

  const attached = data.run_mode === "attached";
  const items = [
    { value: "overview", label: "Overview" },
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
        eyebrow={back}
        facts={
          <>
            <ComputeStatePill compute={data} size="md" />
            <EngineBadge engine={data.engine} />
            <span>{KIND_LABEL[data.kind]}</span>
            <span>{attached ? RUN_MODE_LABEL.attached : `${RUN_MODE_LABEL.managed}, ${PLACEMENT_LABEL[data.placement].toLowerCase()}`}</span>
            <span>Owner {data.owner}</span>
          </>
        }
        actions={
          <>
            {canManage ? <StartStopButton compute={data} size="md" /> : null}
            {isOwner ? (
              <Button icon={Trash2} onClick={() => setDeleting(true)}>
                Delete
              </Button>
            ) : null}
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
