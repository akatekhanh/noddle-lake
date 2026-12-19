import type { ReactNode } from "react";

export type Column<T> = {
  id: string;
  header: string;
  cell: (row: T) => ReactNode;
  /** Makes the column sortable (client side). */
  sortValue?: (row: T) => string | number;
  /** Right-aligned, tabular numerals: counts, sizes, durations. */
  numeric?: boolean;
  /** Explicit alignment; `numeric` implies right. */
  align?: "left" | "right" | "center";
  /** Monospace identifier cell (ids, FQNs, hashes). */
  mono?: boolean;
  /** Fixed CSS width of a hugging column, e.g. "7rem". */
  width?: string;
  /** Short explanation shown in a tooltip next to the header. */
  headerHint?: string;
  /**
   * The one long-text column (description, expression): it takes the free
   * width and wraps, never truncates. Every other column hugs its content.
   */
  flex?: boolean;
  /** Boolean flags rendered as small chips under the cell, only when true. */
  flags?: (row: T) => string[];
  /** Hide on narrow screens so the table never scrolls sideways. */
  hideBelow?: "sm" | "md" | "lg";
};

export type SortState = { id: string; desc: boolean } | null;

/** Row heights: compact 32px for long operational lists, default 36px. */
export type TableDensity = "compact" | "default";

/** Controlled row selection by row key. */
export type TableSelection = {
  selected: readonly string[];
  onChange: (keys: string[]) => void;
};
