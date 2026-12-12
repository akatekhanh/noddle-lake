"use client";

import { Copy, PanelRightOpen, X } from "lucide-react";
import { Button } from "@/components/kit";
import type { QueryResult } from "@/lib/gateway/run-query";
import { cellPreview } from "./cells";
import { selectionLabel, type GridSelection } from "./grid-selection";

type Props = {
  result: QueryResult;
  selection: GridSelection;
  onCopy: () => void;
  onOpen: (row: number, col: number) => void;
  onClear: () => void;
};

/**
 * The strip under the grid: what is selected, with Copy (and Open value for
 * a cell); a hint on how to select while nothing is.
 */
export function SelectionBar({ result, selection, onCopy, onOpen, onClear }: Props) {
  if (!selection) {
    return (
      <p className="min-h-7 text-[11px] text-muted">
        Select a cell, a row number or a column header to copy it; double-click a cell to see its full value.
      </p>
    );
  }
  const value = selection.kind === "cell" ? result.rows[selection.row]?.[selection.col] : undefined;
  return (
    <div className="flex min-h-7 flex-wrap items-center gap-x-3 gap-y-1 text-xs">
      <span aria-live="polite" className="font-medium text-ink">
        {selectionLabel(selection, result)}
      </span>
      {selection.kind === "cell" ? (
        <span className="min-w-0 flex-1 truncate font-mono text-muted">
          {value === null || value === undefined ? "NULL" : cellPreview(value)}
        </span>
      ) : (
        <span className="flex-1" />
      )}
      <span className="flex items-center gap-1">
        {selection.kind === "cell" ? (
          <Button size="sm" variant="ghost" icon={PanelRightOpen} onClick={() => onOpen(selection.row, selection.col)}>
            Open value
          </Button>
        ) : null}
        <Button size="sm" variant="ghost" icon={Copy} onClick={onCopy}>
          Copy {selection.kind}
        </Button>
        <Button size="sm" variant="ghost" iconOnly icon={X} aria-label="Clear selection" onClick={onClear} />
      </span>
    </div>
  );
}
