"use client";

import { AclPanel } from "@/features/permissions/acl/acl-panel";
import type { Job } from "@/lib/api/types";
import { shortId } from "../job-format";
import { useJobAcl, useJobAclWriter } from "../queries";

/** Permissions tab: the job's ACL (CAN_VIEW < CAN_MANAGE_RUN < CAN_MANAGE < IS_OWNER). */
export function RunPermissions({ job }: { job: Job }) {
  const acl = useJobAcl(job.id);
  const writer = useJobAclWriter(job.id);
  return <AclPanel type="job" objectLabel={`job ${shortId(job.id)}`} owner={job.owner} acl={acl} writer={writer} />;
}
