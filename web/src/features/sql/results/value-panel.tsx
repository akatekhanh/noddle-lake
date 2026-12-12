"use client";

import { Copy } from "lucide-react";
import { Button, SlideOver } from "@/components/kit";
import type { QueryColumn } from "@/lib/gateway/run-query";
import { cellFull } from "./cells";
import { FAMILY_LABEL, typeFamily } from "./column-types";

type Props = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  column: QueryColumn | undefined;
  row: number;
  value: unknown;
  onCopy: () => void;
};

/** The full value of one result cell, in the right-side slide-over: wrapped text, nested values as indented JSON. */
export function ValuePanel({ open, onOpenChange, column, row, value, onCopy }: Props) {
  const isNull = value === null || value === undefined;
  return (
    <SlideOver
      open={open}
      onOpenChange={onOpenChange}
      title={column?.name ?? "Value"}
      subtitle={column ? `Row ${row + 1} - ${FAMILY_LABEL[typeFamily(column.type)]}, ${column.type}` : undefined}
      expandable
      actions={<Button size="sm" variant="ghost" icon={Copy} onClick={onCopy} aria-label="Copy value" iconOnly />}
    >
      {isNull ? (
        <p className="text-xs text-muted">This cell is NULL.</p>
      ) : (
        <pre className="rounded-md bg-subtle p-3 font-mono text-xs break-words whitespace-pre-wrap text-foreground">{cellFull(value)}</pre>
      )}
    </SlideOver>
  );
}
