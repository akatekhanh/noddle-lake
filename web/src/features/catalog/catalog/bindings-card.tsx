"use client";

import { Plus, Trash2 } from "lucide-react";
import { useState } from "react";
import { Button, Card, ConfirmDialog, DataTable, EmptyState, Select, useToast, type Column } from "@/components/kit";
import { useWorkspaces } from "@/lib/api/queries";
import type { CatalogInfo, WorkspaceBinding } from "@/lib/api/types";
import { useBindings, useUpdateBindings } from "../queries";
import { AddBindingDialog } from "./add-binding-dialog";
import { BINDING_TYPES } from "./binding-types";

type Props = { catalog: CatalogInfo; canManage: boolean };

export function BindingsCard({ catalog, canManage }: Props) {
  const bindings = useBindings(catalog.name);
  const workspaces = useWorkspaces();
  const update = useUpdateBindings(catalog.name);
  const { toast } = useToast();
  const [adding, setAdding] = useState(false);
  const [removing, setRemoving] = useState<WorkspaceBinding | null>(null);
  const nameOf = (id: string) => workspaces.data?.find((w) => w.id === id)?.name;

  const changeType = (binding: WorkspaceBinding, type: string) =>
    update.mutate(
      { add: [{ workspace_id: binding.workspace_id, binding_type: type as WorkspaceBinding["binding_type"] }] },
      { onSuccess: () => toast({ title: "Binding updated." }), onError: () => toast({ title: "Could not update the binding", tone: "error" }) },
    );

  const columns: Column<WorkspaceBinding>[] = [
    {
      id: "workspace",
      header: "Workspace",
      flex: true,
      sortValue: (row) => nameOf(row.workspace_id) ?? row.workspace_id,
      cell: (row) =>
        nameOf(row.workspace_id) ? (
          <span className="font-medium text-ink">{nameOf(row.workspace_id)}</span>
        ) : (
          <span className="font-mono text-xs break-all">{row.workspace_id}</span>
        ),
      flags: (row) => (nameOf(row.workspace_id) ? [] : ["not your workspace"]),
    },
    {
      id: "type",
      header: "Access",
      cell: (row) =>
        canManage ? (
          <div className="w-36">
            <Select size="sm" aria-label="Access" value={row.binding_type} onValueChange={(value) => changeType(row, value)} options={BINDING_TYPES} />
          </div>
        ) : (
          BINDING_TYPES.find((t) => t.value === row.binding_type)?.label
        ),
    },
  ];
  if (canManage) {
    columns.push({
      id: "remove",
      header: "",
      cell: (row) => <Button size="sm" variant="ghost" iconOnly icon={Trash2} aria-label="Remove binding" onClick={() => setRemoving(row)} />,
    });
  }

  return (
    <Card
      title="Workspace bindings"
      description={catalog.isolation_mode === "ISOLATED" ? "Workspaces that can reach this catalog." : "Kept, but not enforced while the catalog is open."}
      actions={
        canManage ? (
          <Button size="sm" icon={Plus} onClick={() => setAdding(true)}>
            Bind workspace
          </Button>
        ) : null
      }
      flush
    >
      <DataTable
        aria-label="Workspace bindings"
        urlPrefix="b_"
        columns={columns}
        rows={bindings.data?.bindings}
        rowKey={(row) => row.workspace_id}
        error={bindings.error}
        onRetry={() => void bindings.refetch()}
        empty={<EmptyState kind="no-data" compact title="No bindings" description="No workspace is bound to this catalog." />}
      />
      <AddBindingDialog
        open={adding}
        onOpenChange={setAdding}
        catalog={catalog.name}
        bound={bindings.data?.bindings.map((b) => b.workspace_id) ?? []}
      />
      <ConfirmDialog
        open={removing !== null}
        onOpenChange={(open) => {
          if (!open) {
            setRemoving(null);
            update.reset();
          }
        }}
        title="Remove binding"
        description={`${nameOf(removing?.workspace_id ?? "") ?? "This workspace"} can no longer reach ${catalog.name} while it is isolated.`}
        confirmLabel="Remove"
        pending={update.isPending}
        error={update.error}
        onConfirm={() =>
          removing &&
          update.mutate(
            { remove: [{ workspace_id: removing.workspace_id }] },
            {
              onSuccess: () => {
                toast({ title: "Binding removed." });
                setRemoving(null);
              },
            },
          )
        }
      />
    </Card>
  );
}
