"use client";

import { Skeleton, SlideOver, StatusPill, TabPanel, Tabs } from "@/components/kit";
import { QueryFailure } from "@/features/catalog/shared/query-state";
import { useSession } from "@/lib/session/session-context";
import { useUrlState } from "@/lib/url-state";
import { holdsAtLeast, isActive, kindLabel, shortId } from "../job-format";
import { useJob } from "../queries";
import { CancelRun } from "./cancel-run";
import { RunOverview } from "./run-overview";
import { RunPermissions } from "./run-permissions";

type Props = { id: string | null; onClose: () => void };

const OVERVIEW = { value: "overview", label: "Overview" };
const PERMISSIONS = { value: "permissions", label: "Permissions" };

/**
 * Run detail in a right slide-over (?run=<id>, tab in ?runtab=). Cancel shows
 * from CAN_MANAGE_RUN and the Permissions tab from CAN_MANAGE, read from the
 * job's caller_level; the server still checks every call.
 */
export function RunSlideOver({ id, onClose }: Props) {
  const { principal } = useSession();
  const { get, patch } = useUrlState();
  const job = useJob(id);
  const data = job.data;
  const canManage = data ? holdsAtLeast(data, "CAN_MANAGE") : false;
  const canCancel = data ? isActive(data) && holdsAtLeast(data, "CAN_MANAGE_RUN") : false;
  const tab = canManage && get("runtab") === "permissions" ? "permissions" : "overview";

  return (
    <SlideOver
      open={id !== null}
      onOpenChange={(open) => !open && onClose()}
      title={data ? `${kindLabel(data.kind)} run ${shortId(data.id)}` : "Run"}
      subtitle={data ? <StatusPill status={data.status} size="md" /> : undefined}
      actions={canCancel && data ? <CancelRun job={data} /> : null}
      expandable
    >
      {data ? (
        <Tabs aria-label="Run detail" value={tab} onValueChange={(next) => patch({ runtab: next === "overview" ? null : next }, "push")} items={canManage ? [OVERVIEW, PERMISSIONS] : [OVERVIEW]}>
          <TabPanel value="overview">
            {isActive(data) && !canCancel ? (
              <p className="mb-3 text-xs text-muted">Cancelling needs CAN_MANAGE_RUN on this job; the owner and workspace admins have it.</p>
            ) : null}
            <RunOverview job={data} me={principal} now={job.dataUpdatedAt} />
          </TabPanel>
          {canManage ? (
            <TabPanel value="permissions">
              <RunPermissions job={data} />
            </TabPanel>
          ) : null}
        </Tabs>
      ) : job.error ? (
        <QueryFailure error={job.error} onRetry={() => void job.refetch()} what="run" privilege="CAN_VIEW" securable="this job" />
      ) : (
        <div className="flex flex-col gap-2">
          <Skeleton className="h-5 w-1/2" />
          <Skeleton className="h-24 w-full" />
        </div>
      )}
    </SlideOver>
  );
}
