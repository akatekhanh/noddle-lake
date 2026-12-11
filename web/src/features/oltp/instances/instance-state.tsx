"use client";

import { StatusPill } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { DatabaseInstance } from "@/lib/api/types";
import { JobState } from "../shared/job-state";
import { oltpKeys } from "../queries";
import { useTrackedJob } from "../use-tracked-job";

/** AVAILABLE, or the provisioning job's progress while PROVISIONING. */
export function InstanceState({ instance }: { instance: DatabaseInstance }) {
  const ws = useWorkspaceRoute().workspace.id;
  const provisioning = instance.state === "PROVISIONING";
  const job = useTrackedJob(instance.last_job_id, oltpKeys.instances(ws), provisioning);
  if (!provisioning) return <StatusPill status="available" label="Available" />;
  return (
    <JobState
      job={job.data}
      labels={{ pending: "Queued", running: "Provisioning", succeeded: "Provisioned", failed: "Provisioning failed" }}
      fallback={["provisioning", "Provisioning"]}
    />
  );
}
