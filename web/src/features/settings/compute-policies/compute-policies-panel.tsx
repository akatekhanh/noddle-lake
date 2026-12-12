"use client";

import { Plus } from "lucide-react";
import { useState } from "react";
import { Button, Card, ConfirmDialog, DataTable, EmptyState, SlideOver, useToast, type Column } from "@/components/kit";
import { ObjectPermissionsPanel } from "@/features/permissions/object";
import type { ComputePolicy } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import { useComputePolicies, useDeleteComputePolicy } from "../queries";
import { CreatePolicyDialog } from "./create-policy-dialog";

type Props = { workspaceId: string; admin: boolean };

const POLICY_PARAM = "policy";

function limits(policy: ComputePolicy): string {
  const parts = [
    policy.sizes?.length ? `sizes ${policy.sizes.join(", ")}` : null,
    policy.max_workers ? `up to ${policy.max_workers} workers` : null,
    policy.max_auto_stop_minutes !== undefined ? (policy.max_auto_stop_minutes === 0 ? "auto-stop off allowed" : `auto-stop within ${policy.max_auto_stop_minutes} min`) : null,
  ];
  return parts.filter(Boolean).join("; ") || "-";
}

/**
 * Compute policies: everyone sees the ones they may use; workspace admins
 * create, edit and delete them and grant CAN_USE through the permissions API.
 */
export function ComputePoliciesPanel({ workspaceId, admin }: Props) {
  const policies = useComputePolicies(workspaceId);
  const remove = useDeleteComputePolicy(workspaceId);
  const { get, patch } = useUrlState();
  const { toast } = useToast();
  const [creating, setCreating] = useState(false);
  const [deleting, setDeleting] = useState<ComputePolicy | null>(null);
  const [editing, setEditing] = useState<ComputePolicy | null>(null);
  const open = policies.data?.find((p) => p.id === get(POLICY_PARAM)) ?? null;

  const columns: Column<ComputePolicy>[] = [
    {
      id: "name",
      header: "Policy",
      cell: (row) => <span className="font-medium break-all text-ink">{row.name}</span>,
      sortValue: (row) => row.name,
      flags: (row) => (row.allow_serverless ? ["serverless"] : []),
    },
    { id: "engines", header: "Engines", cell: (row) => row.engines?.join(", ") || "any" },
    { id: "limits", header: "Limits", flex: true, cell: (row) => limits(row) },
  ];
  if (admin) {
    columns.push({
      id: "actions",
      header: "",
      cell: (row) => (
        <span className="flex gap-1">
          <Button size="sm" variant="ghost" onClick={() => setEditing(row)} aria-label={`Edit ${row.name}`}>
            Edit
          </Button>
          <Button size="sm" variant="ghost" onClick={() => patch({ [POLICY_PARAM]: row.id ?? null }, "push")} aria-label={`Permissions of ${row.name}`}>
            Permissions
          </Button>
          <Button size="sm" variant="ghost" onClick={() => setDeleting(row)} aria-label={`Delete ${row.name}`}>
            Delete
          </Button>
        </span>
      ),
    });
  }

  return (
    <div className="flex flex-col gap-3">
      <Card
        title="Compute policies"
        description={admin ? "Members with CAN_USE on a policy may create computes within its limits." : "Policies you may create computes under."}
        actions={
          admin ? (
            <Button size="sm" variant="primary" icon={Plus} onClick={() => setCreating(true)}>
              Create policy
            </Button>
          ) : null
        }
        flush
      >
        <DataTable
          aria-label="Compute policies"
          urlPrefix="cp_"
          columns={columns}
          rows={policies.data}
          rowKey={(row) => row.id ?? row.name}
          error={policies.error}
          onRetry={() => void policies.refetch()}
          defaultSort={{ id: "name", desc: false }}
          empty={
            <EmptyState
              kind="no-data"
              compact
              title="No compute policies"
              description={admin ? "Create a policy to let members create computes within limits." : "No policy grants you CAN_USE here."}
            />
          }
        />
      </Card>
      {admin ? <CreatePolicyDialog workspaceId={workspaceId} open={creating} onOpenChange={setCreating} /> : null}
      {admin && editing ? (
        <CreatePolicyDialog key={editing.id} workspaceId={workspaceId} open policy={editing} onOpenChange={(next) => !next && setEditing(null)} />
      ) : null}
      <SlideOver open={open !== null} onOpenChange={(next) => !next && patch({ [POLICY_PARAM]: null })} title={open?.name ?? "Policy"} subtitle="Compute policy permissions">
        {open?.id ? <ObjectPermissionsPanel objectType="compute-policies" objectId={open.id} objectLabel={`compute policy ${open.name}`} /> : null}
      </SlideOver>
      <ConfirmDialog
        open={deleting !== null}
        onOpenChange={(next) => {
          if (!next) {
            setDeleting(null);
            remove.reset();
          }
        }}
        title="Delete compute policy"
        description={
          <>
            Members can no longer create computes under <span className="font-medium text-ink">{deleting?.name}</span>. Computes already created keep
            running.
          </>
        }
        confirmLabel="Delete"
        pending={remove.isPending}
        error={remove.error}
        onConfirm={() =>
          deleting?.id &&
          remove.mutate(deleting.id, {
            onSuccess: () => {
              toast({ title: `Compute policy ${deleting.name} deleted.` });
              setDeleting(null);
            },
          })
        }
      />
    </div>
  );
}
