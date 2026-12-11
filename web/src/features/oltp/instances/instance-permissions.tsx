"use client";

import { AclPanel } from "@/features/permissions/acl/acl-panel";
import type { DatabaseInstance } from "@/lib/api/types";
import { useInstanceAcl } from "../queries";

/** Instance ACL: CAN_USE / CAN_MANAGE for users and groups; IS_OWNER is never granted. */
export function InstancePermissions({ instance }: { instance: DatabaseInstance }) {
  const { acl, writer } = useInstanceAcl(instance.name);
  return <AclPanel type="database_instance" objectLabel={`instance ${instance.name}`} owner={instance.owner} acl={acl} writer={writer} />;
}
