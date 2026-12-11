import type { ReactNode } from "react";

export type Column<T> = {
  id: string;
  header: string;
  cell: (row: T) => ReactNode;
  /** Makes the column sortable (client side). */
  sortValue?: (row: T) => string | number;
  /** Right-aligned, tabular numerals: counts, sizes, durations. */
  numeric?: boolean;
  /**
   * The one long-text column (description, expression): it takes the free
   * width and wraps, never truncates. Every other column hugs its content.
   */
  flex?: boolean;
  /** Boolean flags rendered as small chips under the cell, only when true. */
  flags?: (row: T) => string[];
  /** Hide on narrow screens so the table never scrolls sideways. */
  hideBelow?: "sm" | "md";
};

export type SortState = { id: string; desc: boolean } | null;
