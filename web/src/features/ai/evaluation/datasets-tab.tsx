"use client";

import { ListPlus, Plus, Trash2 } from "lucide-react";
import { useState } from "react";
import { Button, Card, ConfirmDialog, DataTable, EmptyState, useToast, type Column } from "@/components/kit";
import { GatedButton } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { useHoldsCheck } from "@/features/permissions/queries";
import type { EvaluationDataset } from "@/lib/api/endpoints/ai-agents";
import { formatTimestamp } from "@/lib/format";
import { useSession } from "@/lib/session/session-context";
import { AddExamplesPanel } from "./add-examples-panel";
import { CreateDatasetDialog } from "./create-dataset-dialog";
import { useDatasets, useDeleteDataset } from "./queries";

/** The evaluation columns a dataset may have besides request (shown as chips when present). */
const OPTIONAL_COLUMNS = ["expected_response", "expected_facts", "guidelines", "source_trace_id"];

/** Its creator or a WORKSPACE_ADMIN may unregister a dataset. */
export function canUnregister(dataset: EvaluationDataset, principal: string, admin: boolean): boolean {
  return admin || dataset.created_by === principal;
}

function AddExamplesButton({ dataset, onOpen }: { dataset: EvaluationDataset; onOpen: () => void }) {
  const { holds: canModify, checking } = useHoldsCheck("table", dataset.table, "MODIFY");
  return (
    <GatedButton allowed={canModify} checking={checking} reason={`Needs MODIFY on ${dataset.table}.`} size="sm" variant="ghost" icon={ListPlus} aria-label={`Add examples to ${dataset.table}`} onClick={onOpen}>
      Add examples
    </GatedButton>
  );
}

/**
 * Evaluation datasets of the workspace whose table the caller may read: a
 * new one is an empty table or a registered existing table; examples come
 * from an endpoint's traces (MODIFY on the table).
 */
export function DatasetsTab() {
  const { workspace } = useWorkspaceRoute();
  const { principal } = useSession();
  const admin = workspace.level === "WORKSPACE_ADMIN";
  const datasets = useDatasets();
  const remove = useDeleteDataset();
  const { toast } = useToast();
  const [creating, setCreating] = useState(false);
  const [adding, setAdding] = useState<EvaluationDataset | null>(null);
  const [removing, setRemoving] = useState<EvaluationDataset | null>(null);

  const columns: Column<EvaluationDataset>[] = [
    {
      id: "table",
      header: "Table",
      flex: true,
      cell: (d) => <span className="font-mono text-xs break-all text-ink">{d.table}</span>,
      sortValue: (d) => d.table,
      flags: (d) => OPTIONAL_COLUMNS.filter((c) => d.columns?.includes(c)),
    },
    { id: "by", header: "Created by", cell: (d) => <span className="text-xs break-all">{d.created_by}</span>, sortValue: (d) => d.created_by, hideBelow: "md" },
    { id: "created", header: "Created", cell: (d) => <span className="text-xs whitespace-nowrap">{formatTimestamp(d.created_at)}</span>, sortValue: (d) => d.created_at, hideBelow: "sm" },
    {
      id: "actions",
      header: "Actions",
      cell: (d) => (
        <div className="flex gap-1">
          <AddExamplesButton dataset={d} onOpen={() => setAdding(d)} />
          <GatedButton
            allowed={canUnregister(d, principal, admin)}
            reason="Only its creator or a workspace admin may unregister it."
            size="sm"
            variant="ghost"
            icon={Trash2}
            iconOnly
            aria-label={`Unregister ${d.table}`}
            onClick={() => setRemoving(d)}
          />
        </div>
      ),
    },
  ];

  return (
    <>
      <Card
        flush
        title="Datasets"
        count={datasets.data?.length}
        description="Each dataset is a lake table with a request column and, optionally, the expected answer, expected facts and guidelines."
        actions={
          <Button size="sm" variant="primary" icon={Plus} onClick={() => setCreating(true)}>
            New dataset
          </Button>
        }
      >
        <DataTable
          aria-label="Evaluation datasets"
          urlPrefix="ed_"
          columns={columns}
          rows={datasets.data}
          rowKey={(d) => d.id}
          error={datasets.error}
          onRetry={() => void datasets.refetch()}
          defaultSort={{ id: "table", desc: false }}
          empty={<EmptyState kind="no-data" title="No datasets" description="Create an empty table or register one you can read. Datasets whose table you may not read are not listed." />}
        />
      </Card>
      <CreateDatasetDialog open={creating} onOpenChange={setCreating} />
      <AddExamplesPanel dataset={adding} onClose={() => setAdding(null)} />
      <ConfirmDialog
        open={removing !== null}
        onOpenChange={(open) => (open ? null : setRemoving(null))}
        title="Unregister dataset"
        description={`${removing?.table ?? ""} is no longer listed here; the table and the result tables of its runs stay.`}
        confirmLabel="Unregister"
        tone="destructive"
        pending={remove.isPending}
        error={remove.error}
        onConfirm={() =>
          removing &&
          remove.mutate(removing.id, {
            onSuccess: () => {
              toast({ title: `${removing.table} unregistered.` });
              setRemoving(null);
            },
          })
        }
      />
    </>
  );
}
