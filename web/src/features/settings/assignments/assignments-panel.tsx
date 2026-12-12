"use client";

import { Plus, X } from "lucide-react";
import { useState } from "react";
import { Button, Card, ConfirmDialog, DataTable, EmptyState, ErrorBanner, Field, Input, useToast, type Column } from "@/components/kit";
import { isApiError } from "@/lib/api/errors";
import { useGroups } from "@/lib/api/queries";
import type { AssignmentEntitlement, WorkspaceAssignment } from "@/lib/api/types";
import { useDeleteAssignment, useAssignments, useSetAssignment } from "../queries";
import { EntitlementCell } from "./entitlement-cell";
import { ADMIN, canEnter, DEFAULT_ENTITLEMENTS, ENTITLEMENTS, SHORT_LABEL, toggled } from "./entitlements";

type Props = { workspaceId: string; workspaceName: string };

/** Entitlement columns hidden on phones; their checkboxes move under the principal there. */
const PHONE_INLINE: AssignmentEntitlement[] = ["CONSUMER_ACCESS", "ALLOW_COMPUTE_CREATE"];

/**
 * Workspace assignments with entitlements (business-spec entitlements):
 * one row per user, service principal or group; a checkbox per entitlement
 * edits the direct set (PUT replaces it), "inherited" marks entitlements
 * held through a group or as workspace admin. WORKSPACE_ADMIN only.
 */
export function AssignmentsPanel({ workspaceId, workspaceName }: Props) {
  const assignments = useAssignments(workspaceId);
  const set = useSetAssignment(workspaceId);
  const remove = useDeleteAssignment(workspaceId);
  const groups = useGroups();
  const { toast } = useToast();
  const [principal, setPrincipal] = useState("");
  const [removing, setRemoving] = useState<string | null>(null);

  const change = (row: WorkspaceAssignment, name: AssignmentEntitlement, on: boolean) => {
    const next = toggled(row.entitlements, name, on);
    if (next.length === 0) {
      toast({ title: `${row.principal} needs at least one entitlement; remove the assignment instead.` });
      return;
    }
    set.mutate(
      { principal: row.principal, entitlements: next },
      { onSuccess: () => toast({ title: `${row.principal}: ${name} ${on ? "added" : "removed"}.` }) },
    );
  };

  if (isApiError(assignments.error) && assignments.error.code === "PERMISSION_DENIED") {
    return <EmptyState kind="no-permission" compact description="Assignments and entitlements are managed by workspace admins." />;
  }

  const columns: Column<WorkspaceAssignment>[] = [
    {
      id: "principal",
      header: "Principal",
      flex: true,
      cell: (row) => (
        <span className="flex flex-col gap-1.5">
          <span className="flex items-start justify-between gap-2">
            <span className="font-medium break-all text-ink">{row.principal}</span>
            <Button size="sm" variant="ghost" iconOnly icon={X} aria-label={`Unassign ${row.principal}`} onClick={() => setRemoving(row.principal)} />
          </span>
          {/* Phones: the entitlement columns hidden below sm stay editable here. */}
          <span className="flex flex-wrap gap-x-4 gap-y-1 sm:hidden">
            {PHONE_INLINE.map((name) => (
              <label key={name} className="inline-flex items-center gap-1.5 text-xs text-muted">
                <EntitlementCell row={row} name={name} editable pending={set.isPending} onToggle={(on) => change(row, name, on)} />
                {SHORT_LABEL[name] ?? name}
              </label>
            ))}
          </span>
        </span>
      ),
      sortValue: (row) => row.principal,
      flags: (row) => [...(row.principal_type !== "user" ? [row.principal_type.replace("_", " ")] : []), ...(canEnter(row) ? [] : ["no access"])],
    },
    ...[...ENTITLEMENTS.map((e) => e.name), ADMIN].map(
      (name): Column<WorkspaceAssignment> => ({
        id: name,
        header: SHORT_LABEL[name] ?? name,
        cell: (row) => <EntitlementCell row={row} name={name} editable pending={set.isPending} onToggle={(on) => change(row, name, on)} />,
        hideBelow: PHONE_INLINE.includes(name) ? "sm" : undefined,
      }),
    ),
  ];

  const assign = () => {
    const name = principal.trim();
    if (name === "") return;
    set.mutate(
      { principal: name, entitlements: DEFAULT_ENTITLEMENTS },
      {
        onSuccess: () => {
          toast({ title: `${name} assigned to ${workspaceName}.` });
          setPrincipal("");
        },
      },
    );
  };

  return (
    <div className="flex flex-col gap-3">
      <Card title="Assign a principal" description="New assignments get workspace and SQL access; change them in the table.">
        <form
          className="flex flex-wrap items-end gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            assign();
          }}
        >
          <div className="min-w-48 flex-1">
            <Field id="assign-principal" label="User, service principal or group">
              <Input id="assign-principal" list="assign-groups" autoComplete="off" value={principal} onChange={(event) => setPrincipal(event.target.value)} />
            </Field>
            <datalist id="assign-groups">
              {groups.data?.map((g) => <option key={g.id} value={g.displayName} />)}
            </datalist>
          </div>
          <Button type="submit" variant="primary" icon={Plus} loading={set.isPending && principal !== ""} disabled={principal.trim() === ""}>
            Assign
          </Button>
        </form>
      </Card>
      {set.error ? <ErrorBanner error={set.error} /> : null}
      <Card
        title="Assignments"
        description="A checkbox is a direct entitlement; inherited ones come through a group or the admin entitlement."
        flush
      >
        <DataTable
          aria-label={`Assignments in ${workspaceName}`}
          urlPrefix="as_"
          columns={columns}
          rows={assignments.data}
          rowKey={(row) => row.principal}
          error={assignments.error}
          onRetry={() => void assignments.refetch()}
          defaultSort={{ id: "principal", desc: false }}
          empty={<EmptyState kind="no-data" compact title="No assignments" description="Assign users, service principals or groups to let them in." />}
        />
      </Card>
      <ul aria-label="Entitlements" className="flex flex-col gap-0.5 text-xs text-muted">
        {ENTITLEMENTS.map((e) => (
          <li key={e.name}>
            <span className="font-medium text-ink">{SHORT_LABEL[e.name]}</span> ({e.name}): {e.allows}.
          </li>
        ))}
        <li>
          <span className="font-medium text-ink">Admin</span> (WORKSPACE_ADMIN): every entitlement, the members and every job here; no data access.
        </li>
        <li>A principal needs workspace, SQL or consumer access to use the workspace at all.</li>
      </ul>
      <ConfirmDialog
        open={removing !== null}
        onOpenChange={(open) => {
          if (!open) {
            setRemoving(null);
            remove.reset();
          }
        }}
        title="Unassign"
        description={
          <>
            <span className="font-medium text-ink">{removing}</span> loses its direct entitlements here. It keeps any it holds through a group; grants on
            data stay.
          </>
        }
        confirmLabel="Unassign"
        pending={remove.isPending}
        error={remove.error}
        onConfirm={() =>
          removing &&
          remove.mutate(removing, {
            onSuccess: () => {
              toast({ title: `${removing} unassigned.` });
              setRemoving(null);
            },
          })
        }
      />
    </div>
  );
}
