"use client";

import { Plus, Trash2 } from "lucide-react";
import { useState } from "react";
import { Button, Card, ConfirmDialog, DataTable, EmptyState, useToast, type Column } from "@/components/kit";
import { formatTimestamp } from "@/lib/format";
import type { ColumnInfo, ColumnMask } from "@/lib/api/types";
import { usePolicyMutation } from "../queries";

type Props = {
  table: string;
  masks: ColumnMask[];
  columns: ColumnInfo[] | undefined;
  onAdd: () => void;
  onEdit: (column: string) => void;
};

export function ColumnMasksCard({ table, masks, columns, onAdd, onEdit }: Props) {
  const [removing, setRemoving] = useState<string | null>(null);
  const mutation = usePolicyMutation(table);
  const { toast } = useToast();
  // One mask per column: adding is pointless once every known column has one.
  const allMasked = columns !== undefined && columns.length > 0 && columns.every((c) => masks.some((m) => m.column === c.name));

  const definitions: Column<ColumnMask>[] = [
    { id: "column", header: "Column", cell: (row) => <span className="font-medium text-ink">{row.column}</span>, sortValue: (row) => row.column },
    { id: "expression", header: "Expression", flex: true, cell: (row) => <code className="text-xs break-all">{row.expression}</code> },
    { id: "updated", header: "Updated", numeric: true, cell: (row) => formatTimestamp(row.updated_at), sortValue: (row) => row.updated_at, hideBelow: "md" },
    {
      id: "remove",
      header: "",
      cell: (row) => (
        <Button
          size="sm"
          variant="ghost"
          iconOnly
          icon={Trash2}
          aria-label={`Remove mask on ${row.column}`}
          onClick={(event) => {
            event.stopPropagation();
            setRemoving(row.column);
          }}
        />
      ),
    },
  ];

  return (
    <Card
      title="Column masks"
      description="Readers see the expression's value instead of the column's."
      actions={
        <Button size="sm" icon={Plus} onClick={onAdd} disabled={allMasked}>
          Add mask
        </Button>
      }
      flush
    >
      <DataTable
        aria-label="Column masks"
        urlPrefix="m_"
        columns={definitions}
        rows={masks}
        rowKey={(row) => row.column}
        onRowClick={(row) => onEdit(row.column)}
        defaultSort={{ id: "column", desc: false }}
        empty={<EmptyState kind="no-data" compact title="No column masks" description="Every column is read as stored." />}
      />
      <ConfirmDialog
        open={removing !== null}
        onOpenChange={(open) => {
          if (!open) {
            setRemoving(null);
            mutation.reset();
          }
        }}
        title="Remove the column mask"
        description={`Readers see ${removing ?? "the column"} unmasked from their next query.`}
        confirmLabel="Remove mask"
        pending={mutation.isPending}
        error={mutation.error}
        onConfirm={() =>
          removing &&
          mutation.mutate(
            { kind: "remove-mask", column: removing },
            {
              onSuccess: () => {
                toast({ title: `Mask on ${removing} removed.` });
                setRemoving(null);
              },
            },
          )
        }
      />
    </Card>
  );
}
