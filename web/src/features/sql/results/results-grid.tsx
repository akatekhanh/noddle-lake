"use client";

import { useMemo, useRef, type KeyboardEvent } from "react";
import { cn } from "@/components/kit";
import type { QueryResult } from "@/lib/gateway/run-query";
import { cellPreview } from "./cells";
import { typeFamily, type TypeFamily } from "./column-types";
import { GridHeaderCell } from "./grid-header";
import { moveSelection, type GridSelection } from "./grid-selection";
import { useColumnWidths } from "./use-column-widths";
import { revealTop, useVirtualRows } from "./use-virtual-rows";

export const ROW_HEIGHT = 28;
const HEADER_HEIGHT = 33;

type Props = {
  result: QueryResult;
  selection: GridSelection;
  onSelect: (selection: GridSelection) => void;
  /** Copy the selection (Cmd/Ctrl+C in the grid). */
  onCopy: () => void;
  /** Open the selected cell in the value panel (Enter, double click). */
  onOpen: (row: number, col: number) => void;
};

function Value({ value, family }: { value: unknown; family: TypeFamily }) {
  if (value === null || value === undefined) {
    return <span className="inline-flex h-4.5 items-center rounded bg-subtle px-1 text-[10px] font-medium text-muted italic">NULL</span>;
  }
  if (typeof value === "boolean") return <span className={value ? "text-ink" : "text-muted"}>{String(value)}</span>;
  const text = cellPreview(value);
  if (family === "nested" || typeof value === "object") return <span className="text-foreground">{text}</span>;
  return <>{text}</>;
}

/**
 * Query results: one scroll box on both axes with a sticky header row and a
 * sticky row-number column. Rows are windowed (only those near the viewport
 * render), columns can be resized, and a click selects a cell, a row (its
 * number) or a column (its header); arrows move, Cmd/Ctrl+C copies, Enter
 * opens the full value. NULL is a small marker, numbers right-aligned with
 * tabular numerals, long text cut to one line.
 */
export function ResultsGrid({ result, selection, onSelect, onCopy, onOpen }: Props) {
  const scroller = useRef<HTMLDivElement>(null);
  const { columns, rows } = result;
  const families = useMemo(() => columns.map((c) => typeFamily(c.type)), [columns]);
  const { widths, setWidth, reset } = useColumnWidths(columns, rows);
  const view = useVirtualRows(scroller, rows.length, ROW_HEIGHT, HEADER_HEIGHT);
  const gutter = Math.max(40, String(rows.length).length * 8 + 20);
  const total = gutter + widths.reduce((sum, w) => sum + w, 0);

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "c" && selection) {
      if (window.getSelection?.()?.toString()) return; // the user selected text with the mouse
      event.preventDefault();
      onCopy();
    } else if (event.key === "Enter" && selection?.kind === "cell") {
      event.preventDefault();
      onOpen(selection.row, selection.col);
    } else if (event.key === "Escape" && selection) {
      onSelect(null);
    } else if (event.key.startsWith("Arrow")) {
      event.preventDefault();
      const next = moveSelection(selection, event.key, rows.length, columns.length);
      const element = scroller.current;
      if (next?.kind === "cell" && element) {
        element.scrollTop = revealTop(next.row, ROW_HEIGHT, element.scrollTop, element.clientHeight - HEADER_HEIGHT);
      }
      onSelect(next);
    }
  };

  const select = (next: GridSelection) => {
    onSelect(next);
    scroller.current?.focus({ preventScroll: true });
  };

  return (
    <div
      ref={scroller}
      tabIndex={0}
      onKeyDown={onKeyDown}
      aria-label="Results grid. Arrow keys move, Cmd or Ctrl+C copies, Enter opens a value."
      className="max-h-[60dvh] min-h-24 overflow-auto rounded-md border border-border bg-surface focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-accent"
    >
      <table aria-label="Query results" aria-rowcount={rows.length + 1} className="table-fixed border-separate border-spacing-0 text-xs" style={{ width: total }}>
        <colgroup>
          <col style={{ width: gutter }} />
          {widths.map((width, index) => (
            <col key={index} style={{ width }} />
          ))}
        </colgroup>
        <thead>
          <tr>
            <th scope="col" className="sticky top-0 left-0 z-20 h-8 border-r border-b border-border bg-subtle px-2 text-right font-normal text-muted">
              #
            </th>
            {columns.map((column, index) => (
              <GridHeaderCell
                key={`${column.name}-${index}`}
                column={column}
                width={widths[index]!}
                numeric={families[index] === "number"}
                selected={selection?.kind === "column" && selection.col === index}
                onSelect={() => select({ kind: "column", col: index })}
                onResize={(width) => setWidth(index, width)}
                onReset={() => reset(index)}
              />
            ))}
          </tr>
        </thead>
        <tbody>
          {view.padTop > 0 ? <tr aria-hidden style={{ height: view.padTop }} /> : null}
          {rows.slice(view.start, view.end).map((row, offset) => {
            const rowIndex = view.start + offset;
            const rowSelected = selection?.kind === "row" && selection.row === rowIndex;
            return (
              <tr key={rowIndex} aria-rowindex={rowIndex + 2} className={cn("group", rowSelected && "bg-accent-soft")} style={{ height: ROW_HEIGHT }}>
                <th
                  scope="row"
                  onClick={() => select({ kind: "row", row: rowIndex })}
                  title={`Select row ${rowIndex + 1}`}
                  className={cn(
                    "sticky left-0 z-[5] cursor-pointer border-r border-b border-border px-2 text-right font-normal text-muted tabular-nums hover:text-ink",
                    rowSelected ? "bg-accent-soft text-ink" : "bg-subtle",
                  )}
                >
                  {rowIndex + 1}
                </th>
                {row.map((value, col) => {
                  const cellSelected = selection?.kind === "cell" && selection.row === rowIndex && selection.col === col;
                  const columnSelected = selection?.kind === "column" && selection.col === col;
                  const family = families[col] ?? "other";
                  return (
                    <td
                      key={col}
                      onClick={() => select({ kind: "cell", row: rowIndex, col })}
                      onDoubleClick={() => onOpen(rowIndex, col)}
                      data-selected={cellSelected || undefined}
                      className={cn(
                        "truncate border-b border-border px-2.5 font-mono whitespace-nowrap text-foreground",
                        family === "number" && "text-right tabular-nums",
                        cellSelected
                          ? "bg-accent-soft shadow-[inset_0_0_0_1px_var(--color-accent)]"
                          : columnSelected
                            ? "bg-accent-soft"
                            : !rowSelected && "group-hover:bg-subtle",
                      )}
                    >
                      <Value value={value} family={family} />
                    </td>
                  );
                })}
              </tr>
            );
          })}
          {view.padBottom > 0 ? <tr aria-hidden style={{ height: view.padBottom }} /> : null}
        </tbody>
      </table>
    </div>
  );
}
