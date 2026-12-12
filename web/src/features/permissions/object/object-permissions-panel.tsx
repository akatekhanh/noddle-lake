"use client";

import { Plus } from "lucide-react";
import { useState } from "react";
import { Button, Card, Chip, ConfirmDialog, DataTable, EmptyState, ErrorBanner, useToast, type Column } from "@/components/kit";
import { isApiError, message } from "@/lib/api/errors";
import { useSession } from "@/lib/session/session-context";
import { aclRows, describeSource, OWNER_LEVEL, withoutDirect, type AclRow } from "./acl-model";
import { ObjectGrantDialog } from "./object-grant-dialog";
import { useObjectPermissionLevels, useObjectPermissions, useWriteObjectPermissions, type ObjectTarget } from "./queries";

type Props = ObjectTarget & {
  /** Shown in dialogs and the table label, e.g. "secret scope deploy-keys". */
  objectLabel: string;
  /** The level that reads and changes this ACL (CAN_MANAGE; MANAGE for secret scopes). */
  manageLevel?: string;
};

type Removal = { principal: string; level: string } | null;

/**
 * ACL of any workspace object over the generic permissions API
 * (business-spec permissions_api). Direct entries can be removed (PUT with
 * the remaining direct entries); grants add with PATCH. Inherited entries -
 * workspace admins, a parent object - show their source and cannot be
 * removed here. Levels and their descriptions come from permission-levels.
 */
export function ObjectPermissionsPanel({ objectType, objectId, objectLabel, manageLevel = "CAN_MANAGE" }: Props) {
  const target = { objectType, objectId };
  const { principal: me } = useSession();
  const acl = useObjectPermissions(target);
  const levels = useObjectPermissionLevels(target, acl.isSuccess);
  const write = useWriteObjectPermissions(target);
  const { toast } = useToast();
  const [granting, setGranting] = useState(false);
  const [removing, setRemoving] = useState<Removal>(null);
  const ladder = levels.data?.map((l) => l.permission_level ?? "") ?? [];
  const order = (a: string, b: string) => ladder.indexOf(a) - ladder.indexOf(b);

  if (isApiError(acl.error) && acl.error.code === "PERMISSION_DENIED") {
    return <EmptyState kind="no-permission" compact description={`Viewing and changing the permissions of this object needs ${manageLevel} on it.`} />;
  }
  if (acl.error && !acl.data) return <ErrorBanner error={acl.error} onRetry={() => void acl.refetch()} />;

  const columns: Column<AclRow>[] = [
    {
      id: "principal",
      header: "Principal",
      cell: (row) => <span className="font-medium break-all text-ink">{row.principal}</span>,
      sortValue: (row) => row.principal,
      flags: (row) => [...(row.principal === me ? ["you"] : []), ...(row.principalType && row.principalType !== "user" ? [row.principalType.replace("_", " ")] : [])],
    },
    {
      id: "direct",
      header: "Direct",
      cell: (row) =>
        row.direct.length === 0 ? (
          <span className="text-muted">-</span>
        ) : (
          <div className="flex flex-wrap gap-1">
            {[...row.direct].sort(order).map((level) => (
              <Chip
                key={level}
                tone={level === OWNER_LEVEL ? "accent" : "outline"}
                onRemove={level === OWNER_LEVEL ? undefined : () => setRemoving({ principal: row.principal, level })}
                removeLabel={`Remove ${level} from ${row.principal}`}
              >
                {level}
              </Chip>
            ))}
          </div>
        ),
    },
    {
      id: "inherited",
      header: "Inherited",
      flex: true,
      cell: (row) =>
        row.inherited.length === 0 ? (
          <span className="text-muted">-</span>
        ) : (
          <ul className="flex flex-col gap-0.5">
            {row.inherited.map((entry) => (
              <li key={`${entry.level}:${entry.from.join(",")}`} className="flex flex-wrap items-center gap-1.5 text-xs text-muted">
                <Chip tone="neutral">{entry.level}</Chip>
                <span>from {entry.from.length > 0 ? entry.from.map(describeSource).join(", ") : "a parent object"}</span>
              </li>
            ))}
          </ul>
        ),
    },
  ];

  const confirmRemoval = () => {
    if (!removing || !acl.data) return;
    write.mutate(
      { mode: "replace", body: withoutDirect(acl.data, removing.principal, removing.level) },
      {
        onSuccess: () => {
          toast({ title: message("privileges_updated") });
          setRemoving(null);
        },
      },
    );
  };

  return (
    <div className="flex flex-col gap-3">
      <Card
        title="Access"
        description={
          ladder.length > 0
            ? `Levels: ${ladder.join(" < ")}. Inherited entries come from workspace admins or a parent object and are changed there.`
            : "Inherited entries come from workspace admins or a parent object and are changed there."
        }
        actions={
          <Button size="sm" variant="primary" icon={Plus} onClick={() => setGranting(true)} disabled={!levels.data}>
            Grant
          </Button>
        }
        flush
      >
        <DataTable
          aria-label={`Permissions on ${objectLabel}`}
          urlPrefix="oacl_"
          columns={columns}
          rows={aclRows(acl.data)}
          rowKey={(row) => row.principal}
          defaultSort={{ id: "principal", desc: false }}
          empty={<EmptyState kind="no-data" compact title="No entries" description="Grant a level to share this object." />}
        />
      </Card>
      <ObjectGrantDialog open={granting} onOpenChange={setGranting} target={target} objectLabel={objectLabel} levels={levels.data ?? []} />
      <ConfirmDialog
        open={removing !== null}
        onOpenChange={(open) => {
          if (!open) {
            setRemoving(null);
            write.reset();
          }
        }}
        title="Remove access"
        description={
          removing ? (
            <>
              Removes {removing.level} from <span className="font-medium text-ink">{removing.principal}</span> on {objectLabel}. Every other direct
              entry is sent again unchanged; inherited entries stay.
            </>
          ) : null
        }
        confirmLabel="Remove"
        onConfirm={confirmRemoval}
        pending={write.isPending}
        error={write.error}
      />
    </div>
  );
}
