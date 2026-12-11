"use client";

import type { UseQueryResult } from "@tanstack/react-query";
import { Plus, ShieldCheck } from "lucide-react";
import { useState } from "react";
import { Button, Card, Chip, DataTable, EmptyState, ErrorBanner, type Column } from "@/components/kit";
import { isApiError } from "@/lib/api/errors";
import type { PermissionsChange, PermissionsList, PrivilegeAssignment } from "@/lib/api/types";
import { useSession } from "@/lib/session/session-context";
import { AclGrantDialog } from "./acl-grant-dialog";
import { aclLevels, OWNER_LEVEL, type WorkspaceObjectType } from "./acl-levels";
import { AclRevokeDialog, type AclRevokeTarget } from "./acl-revoke-dialog";

/** How a panel writes: the API call, and what to do with the ACL it returns. */
export type AclWriter = {
  update: (changes: PermissionsChange[]) => Promise<PermissionsList>;
  onUpdated: (acl: PermissionsList) => void;
};

type Props = {
  type: WorkspaceObjectType;
  /** Shown in dialogs, e.g. "job 1a2b3c4d". */
  objectLabel: string;
  owner?: string;
  acl: UseQueryResult<PermissionsList>;
  writer: AclWriter;
};

/**
 * ACL of a workspace object (job, database instance): one row per principal
 * with its levels from business-spec workspace_objects. Reading it needs
 * CAN_MANAGE; the server checks every change.
 */
export function AclPanel({ type, objectLabel, owner, acl, writer }: Props) {
  const { principal: me } = useSession();
  const [granting, setGranting] = useState(false);
  const [revoking, setRevoking] = useState<AclRevokeTarget | null>(null);
  const ladder = aclLevels(type);

  if (isApiError(acl.error) && acl.error.code === "PERMISSION_DENIED") {
    return (
      <EmptyState
        kind="no-permission"
        compact
        description={`Viewing and changing the permissions of this ${type} needs CAN_MANAGE on it.`}
      />
    );
  }
  if (acl.error && !acl.data) return <ErrorBanner error={acl.error} onRetry={() => void acl.refetch()} />;

  const columns: Column<PrivilegeAssignment>[] = [
    {
      id: "principal",
      header: "Principal",
      cell: (row) => <span className="font-medium text-ink">{row.principal}</span>,
      sortValue: (row) => row.principal,
      flags: (row) => (row.principal === me ? ["you"] : []),
    },
    {
      id: "levels",
      header: "Levels",
      flex: true,
      cell: (row) => (
        <div className="flex flex-wrap gap-1">
          {[...row.privileges]
            .sort((a, b) => ladder.indexOf(a) - ladder.indexOf(b))
            .map((level) => (
              <Chip
                key={level}
                tone={level === OWNER_LEVEL ? "accent" : "outline"}
                onRemove={level === OWNER_LEVEL ? undefined : () => setRevoking({ principal: row.principal, level })}
                removeLabel={`Revoke ${level} from ${row.principal}`}
              >
                {level}
              </Chip>
            ))}
        </div>
      ),
    },
  ];

  return (
    <div className="flex flex-col gap-3">
      {owner ? (
        <p className="flex items-center gap-1.5 text-xs text-muted">
          <ShieldCheck aria-hidden className="size-3.5 text-ink" />
          Owner <span className="font-medium text-ink">{owner}</span> holds {OWNER_LEVEL}; only the owner may transfer ownership.
        </p>
      ) : null}
      <Card
        title="Access"
        description={`Levels: ${ladder.join(" < ")}. Each level includes the ones before it.`}
        actions={
          <Button size="sm" variant="primary" icon={Plus} onClick={() => setGranting(true)}>
            Grant
          </Button>
        }
        flush
      >
        <DataTable
          aria-label={`Permissions on ${objectLabel}`}
          urlPrefix="acl_"
          columns={columns}
          rows={acl.data?.privilege_assignments}
          rowKey={(row) => row.principal}
          defaultSort={{ id: "principal", desc: false }}
          empty={<EmptyState kind="no-data" compact title="No grants" description={`Grant a level to share this ${type}.`} />}
        />
      </Card>
      <AclGrantDialog open={granting} onOpenChange={setGranting} type={type} objectLabel={objectLabel} writer={writer} />
      <AclRevokeDialog target={revoking} onClose={() => setRevoking(null)} objectLabel={objectLabel} writer={writer} />
    </div>
  );
}
