"use client";

import { ScrollText } from "lucide-react";
import { PageBody, PageHeader } from "@/components/kit";
import { AuditLog } from "@/features/audit/audit-log";
import { useAccountWorkspaces } from "../queries";

/** /account/audit: the account's audit log (listAuditEvents, ACCOUNT_ADMIN). */
export function AccountAuditPage() {
  const workspaces = useAccountWorkspaces();
  return (
    <PageBody>
      <PageHeader
        title="Audit log"
        icon={ScrollText}
        description="Who called which operation, from where, and how it ended. Open an event for its details and, for governance changes, the request parameters."
      />
      <AuditLog scope={{ kind: "account" }} workspaces={workspaces.data?.map((w) => ({ id: w.id, name: w.name }))} />
    </PageBody>
  );
}
