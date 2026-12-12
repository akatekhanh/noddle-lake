import type { QueryResult } from "@/lib/gateway/run-query";
import { cellText } from "./cells";

// What is selected in the results grid - one cell, one row or one column -
// and what copying it puts on the clipboard. Pure, for tests.

export type GridSelection = { kind: "cell"; row: number; col: number } | { kind: "row"; row: number } | { kind: "column"; col: number } | null;

/** A value as copied: NULL is empty, nested values compact JSON. */
export function copyValue(value: unknown): string {
  return value === null || value === undefined ? "" : cellText(value);
}

/** Clipboard text: a cell's value, a row's values tab-separated, a column's values one per line. */
export function selectionText(selection: GridSelection, result: QueryResult): string {
  if (!selection) return "";
  if (selection.kind === "cell") return copyValue(result.rows[selection.row]?.[selection.col]);
  if (selection.kind === "row") return (result.rows[selection.row] ?? []).map((v) => copyValue(v).replace(/[\t\r\n]+/g, " ")).join("\t");
  return result.rows.map((row) => copyValue(row[selection.col]).replace(/[\r\n]+/g, " ")).join("\n");
}

/** Short words for the selection, e.g. "region, row 3". */
export function selectionLabel(selection: GridSelection, result: QueryResult): string {
  if (!selection) return "";
  if (selection.kind === "row") return `Row ${selection.row + 1}`;
  const name = result.columns[selection.col]?.name ?? "";
  return selection.kind === "column" ? `Column ${name}` : `${name}, row ${selection.row + 1}`;
}

const MOVES: Record<string, [number, number]> = { ArrowUp: [-1, 0], ArrowDown: [1, 0], ArrowLeft: [0, -1], ArrowRight: [0, 1] };

/** The cell an arrow key moves to; a row or column selection moves from its first cell. */
export function moveSelection(selection: GridSelection, key: string, rows: number, cols: number): GridSelection {
  const move = MOVES[key];
  if (!move || rows === 0 || cols === 0) return selection;
  const from =
    selection === null
      ? { row: 0, col: 0 }
      : selection.kind === "cell"
        ? selection
        : selection.kind === "row"
          ? { row: selection.row, col: 0 }
          : { row: 0, col: selection.col };
  if (selection === null) return { kind: "cell", row: 0, col: 0 };
  const row = Math.min(rows - 1, Math.max(0, from.row + move[0]));
  const col = Math.min(cols - 1, Math.max(0, from.col + move[1]));
  return { kind: "cell", row, col };
}
