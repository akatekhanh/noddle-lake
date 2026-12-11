"use client";

import { Pencil, Plus, Trash2 } from "lucide-react";
import { useState } from "react";
import { Button, Card, ConfirmDialog, EmptyState, useToast } from "@/components/kit";
import { formatTimestamp } from "@/lib/format";
import type { PolicyDefinition } from "@/lib/api/types";
import { usePolicyMutation } from "../queries";

type Props = { table: string; rowFilter: PolicyDefinition | null; onEdit: () => void };

export function RowFilterCard({ table, rowFilter, onEdit }: Props) {
  const [removing, setRemoving] = useState(false);
  const mutation = usePolicyMutation(table);
  const { toast } = useToast();

  return (
    <Card
      title="Row filter"
      description="Readers see only the rows for which the expression is true."
      actions={
        rowFilter ? (
          <>
            <Button size="sm" icon={Pencil} onClick={onEdit}>
              Edit
            </Button>
            <Button size="sm" variant="ghost" icon={Trash2} onClick={() => setRemoving(true)}>
              Remove
            </Button>
          </>
        ) : (
          <Button size="sm" variant="primary" icon={Plus} onClick={onEdit}>
            Add row filter
          </Button>
        )
      }
    >
      {rowFilter ? (
        <div className="flex flex-col gap-2">
          <pre data-testid="row-filter-expression" className="overflow-x-auto rounded-md bg-parchment/50 px-3 py-2 text-xs whitespace-pre-wrap text-ink">
            {rowFilter.expression}
          </pre>
          <p className="text-xs text-muted">
            Set by {rowFilter.updated_by} on <span className="tabular-nums">{formatTimestamp(rowFilter.updated_at)}</span>
          </p>
        </div>
      ) : (
        <EmptyState kind="no-data" compact title="No row filter" description="Every reader with SELECT sees every row." />
      )}
      <ConfirmDialog
        open={removing}
        onOpenChange={(open) => {
          setRemoving(open);
          if (!open) mutation.reset();
        }}
        title="Remove the row filter"
        description="Every reader with SELECT sees every row from their next query."
        confirmLabel="Remove filter"
        pending={mutation.isPending}
        error={mutation.error}
        onConfirm={() =>
          mutation.mutate(
            { kind: "remove-row-filter" },
            {
              onSuccess: () => {
                toast({ title: "Row filter removed." });
                setRemoving(false);
              },
            },
          )
        }
      />
    </Card>
  );
}
