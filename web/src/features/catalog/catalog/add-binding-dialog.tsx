"use client";

import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Select, useToast } from "@/components/kit";
import { useWorkspaces } from "@/lib/api/queries";
import type { WorkspaceBinding } from "@/lib/api/types";
import { useUpdateBindings } from "../queries";
import { BINDING_TYPES } from "./binding-types";

type Props = { open: boolean; onOpenChange: (open: boolean) => void; catalog: string; bound: string[] };

/** Binds one of the caller's workspaces; the API cannot list workspaces the caller is not a member of. */
export function AddBindingDialog({ open, onOpenChange, catalog, bound }: Props) {
  const workspaces = useWorkspaces();
  const update = useUpdateBindings(catalog);
  const { toast } = useToast();
  const [workspace, setWorkspace] = useState("");
  const [type, setType] = useState(BINDING_TYPES[0]!.value);
  const choices = workspaces.data?.filter((w) => !bound.includes(w.id)) ?? [];

  const close = (next: boolean) => {
    if (!next) {
      setWorkspace("");
      update.reset();
    }
    onOpenChange(next);
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Bind a workspace"
      description={`Calls from it may reach ${catalog} while the catalog is isolated.`}
      footer={
        <>
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button
            variant="primary"
            disabled={workspace === ""}
            loading={update.isPending}
            onClick={() =>
              update.mutate(
                { add: [{ workspace_id: workspace, binding_type: type as WorkspaceBinding["binding_type"] }] },
                {
                  onSuccess: () => {
                    toast({ title: "Workspace bound." });
                    close(false);
                  },
                },
              )
            }
          >
            Bind
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Field id="binding-workspace" label="Workspace" hint={choices.length === 0 ? "All your workspaces are bound already." : "Workspaces you are a member of."}>
          <Select
            id="binding-workspace"
            value={workspace}
            onValueChange={setWorkspace}
            placeholder="Choose a workspace"
            options={choices.map((w) => ({ value: w.id, label: w.name }))}
            disabled={choices.length === 0}
          />
        </Field>
        <Field id="binding-type" label="Access">
          <Select id="binding-type" value={type} onValueChange={setType} options={BINDING_TYPES} />
        </Field>
        {update.error ? <ErrorBanner error={update.error} /> : null}
      </div>
    </Dialog>
  );
}
