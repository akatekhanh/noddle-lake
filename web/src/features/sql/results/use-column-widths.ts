"use client";

import { useCallback, useMemo, useState } from "react";
import type { QueryColumn } from "@/lib/gateway/run-query";
import { cellPreview } from "./cells";

// Column widths of the results grid in pixels: a first guess from the
// header and a sample of values, then whatever the user drags them to.

export const MIN_WIDTH = 64;
export const MAX_AUTO_WIDTH = 360;
export const MAX_WIDTH = 1200;
/** Approximate width of one character of the 12px monospace cell font. */
const CHAR = 7.2;
/** Cell padding plus the header's icon and gaps. */
const CHROME = 44;
const SAMPLE = 100;

export function clampWidth(width: number): number {
  return Math.round(Math.min(MAX_WIDTH, Math.max(MIN_WIDTH, width)));
}

/** First guess for each column: the longer of its header and its sampled values, capped. */
export function initialWidths(columns: QueryColumn[], rows: unknown[][]): number[] {
  return columns.map((column, index) => {
    let chars = column.name.length + Math.min(column.type.length, 14) * 0.8;
    for (const row of rows.slice(0, SAMPLE)) {
      const value = row[index];
      const length = value === null || value === undefined ? 4 : cellPreview(value).length;
      if (length > chars) chars = length;
    }
    return clampWidth(Math.min(MAX_AUTO_WIDTH, chars * CHAR + CHROME));
  });
}

export function useColumnWidths(columns: QueryColumn[], rows: unknown[][]) {
  const auto = useMemo(() => initialWidths(columns, rows), [columns, rows]);
  // Keyed by the result's columns, so a new result starts from its own guess.
  const [manual, setManual] = useState<{ for: QueryColumn[]; widths: Record<number, number> }>({ for: columns, widths: {} });
  const overrides = manual.for === columns ? manual.widths : {};
  const widths = auto.map((width, index) => overrides[index] ?? width);

  const setWidth = useCallback(
    (index: number, width: number) =>
      setManual((current) => ({ for: columns, widths: { ...(current.for === columns ? current.widths : {}), [index]: clampWidth(width) } })),
    [columns],
  );
  const reset = useCallback(
    (index: number) =>
      setManual((current) => {
        const next = { ...(current.for === columns ? current.widths : {}) };
        delete next[index];
        return { for: columns, widths: next };
      }),
    [columns],
  );
  return { widths, setWidth, reset };
}
