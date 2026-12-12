"use client";

import { Plus, ScanSearch, ShieldCheck } from "lucide-react";
import { useState } from "react";
import { Button, Card, Chip, DataTable, EmptyState, type Column } from "@/components/kit";
import type { PrivilegeAssignment, SecurableType } from "@/lib/api/types";
import { useSession } from "@/lib/session/session-context";
import { useUrlState } from "@/lib/url-state";
import { ExplainAccess } from "./explain/explain-access";
import { GrantDialog } from "./grant-dialog";
import { canonicalPrivilege } from "./privileges";
import { useHolds, usePermissions } from "./queries";
import { RevokeDialog, type RevokeTarget } from "./revoke-dialog";

type Props = {
  type: SecurableType;
  fullName: string;
  owner?: string;
  /** Only these privileges may be granted here (the system catalog's grantable list); absent: every privilege of the type. */
  grantable?: readonly string[];
  /** Who may grant here when it is not MANAGE (a metastore: its admin); absent: MANAGE holders. */
  canManage?: boolean;
  /** Shown to callers who may not grant, in place of the MANAGE note. */
  readOnlyNote?: string;
};

const MANAGE_NOTE = "You see only your own grants; holders of MANAGE see everyone's.";

/** ?drawer= value of the Explain access slide-over; ?who= is the principal explained. */
export const EXPLAIN_DRAWER = "explain";

/**
 * Direct grants on any metastore securable, grouped by principal. Grant and
 * revoke show only when the caller effectively holds MANAGE
 * (getEffectivePermissions); the server checks every call regardless.
 */
export function PermissionsPanel({ type, fullName, owner, grantable, canManage: manageOverride, readOnlyNote = MANAGE_NOTE }: Props) {
  const { principal: me } = useSession();
  const { get, patch } = useUrlState();
  const permissions = usePermissions(type, fullName);
  const holdsManage = useHolds(type, fullName, "MANAGE");
  const canManage = manageOverride ?? holdsManage;
  const [granting, setGranting] = useState(false);
  const [revoking, setRevoking] = useState<RevokeTarget | null>(null);
  const grants = permissions.data?.privilege_assignments;
  const noun = type.replaceAll("_", " ");

  const columns: Column<PrivilegeAssignment>[] = [
    {
      id: "principal",
      header: "Principal",
      cell: (row) => <span className="font-medium text-ink">{row.principal}</span>,
      sortValue: (row) => row.principal,
      flags: (row) => (row.principal === me ? ["you"] : []),
    },
    {
      id: "privileges",
      header: "Privileges",
      flex: true,
      cell: (row) => (
        <div className="flex flex-wrap gap-1">
          {row.privileges.map(canonicalPrivilege).map((privilege) => (
            <Chip
              key={privilege}
              tone="outline"
              onRemove={canManage ? () => setRevoking({ principal: row.principal, privileges: [privilege] }) : undefined}
              removeLabel={`Revoke ${privilege} from ${row.principal}`}
            >
              {privilege}
            </Chip>
          ))}
        </div>
      ),
    },
  ];
  if (canManage) {
    columns.push({
      id: "actions",
      header: "",
      cell: (row) => (
        <Button size="sm" variant="ghost" onClick={() => setRevoking({ principal: row.principal, privileges: row.privileges.map(canonicalPrivilege) })}>
          Revoke all
        </Button>
      ),
    });
  }

  return (
    <div className="flex flex-col gap-3">
      {owner ? (
        <p className="flex items-center gap-1.5 text-xs text-muted">
          <ShieldCheck aria-hidden className="size-3.5 text-ink" />
          {type === "metastore" ? "Metastore admin" : "Owner"} <span className="font-medium text-ink">{owner}</span> holds every privilege on this {noun}.
        </p>
      ) : null}
      <Card
        title="Grants"
        description={`Direct grants on this ${noun}.${type === "catalog" || type === "schema" ? " They also apply to everything inside it." : ""}`}
        actions={
          <>
            <Button size="sm" icon={ScanSearch} onClick={() => patch({ drawer: EXPLAIN_DRAWER }, "push")}>
              Explain access
            </Button>
            {canManage ? (
              <Button size="sm" variant="primary" icon={Plus} onClick={() => setGranting(true)}>
                Grant
              </Button>
            ) : null}
          </>
        }
        flush
      >
        <DataTable
          aria-label={`Grants on ${fullName}`}
          urlPrefix="g_"
          columns={columns}
          rows={grants}
          rowKey={(row) => row.principal}
          error={permissions.error}
          onRetry={() => void permissions.refetch()}
          defaultSort={{ id: "principal", desc: false }}
          empty={
            <EmptyState
              kind="no-data"
              compact
              title="No direct grants"
              description={canManage ? "Grant privileges to share this object." : readOnlyNote}
            />
          }
        />
      </Card>
      {!canManage && grants && grants.length > 0 ? (
        <p className="text-xs text-muted">{readOnlyNote}</p>
      ) : null}
      <GrantDialog open={granting} onOpenChange={setGranting} type={type} fullName={fullName} grantable={grantable} />
      <RevokeDialog target={revoking} onClose={() => setRevoking(null)} type={type} fullName={fullName} />
      <ExplainAccess
        open={get("drawer") === EXPLAIN_DRAWER}
        onClose={() => patch({ drawer: null, who: null })}
        type={type}
        fullName={fullName}
        principal={get("who") ?? ""}
        onPrincipalChange={(who) => patch({ who: who || null })}
        canManage={canManage}
        suggestions={grants?.map((g) => g.principal).filter((name) => name !== me)}
      />
    </div>
  );
}
