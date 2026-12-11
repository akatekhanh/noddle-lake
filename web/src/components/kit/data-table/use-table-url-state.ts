"use client";

import { useUrlState } from "@/lib/url-state";
import type { SortState } from "./types";

export const PAGE_SIZES = [25, 50, 100] as const;

/**
 * Paging and sorting of one table, kept in the URL as `<prefix>page`,
 * `<prefix>size` and `<prefix>sort` (`name` or `-name`). Use a prefix when
 * two tables share a page. Changes replace history.
 */
export function useTableUrlState(prefix: string, defaultSort: SortState) {
  const { get, patch } = useUrlState();
  const rawSort = get(`${prefix}sort`);
  const sort: SortState = rawSort
    ? { id: rawSort.replace(/^-/, ""), desc: rawSort.startsWith("-") }
    : defaultSort;
  const size = Number(get(`${prefix}size`)) || PAGE_SIZES[0];
  const page = Math.max(1, Number(get(`${prefix}page`)) || 1);

  return {
    sort,
    page,
    size,
    setSort: (next: SortState) =>
      patch({ [`${prefix}sort`]: next ? `${next.desc ? "-" : ""}${next.id}` : null, [`${prefix}page`]: null }),
    setPage: (next: number) => patch({ [`${prefix}page`]: next > 1 ? String(next) : null }),
    setSize: (next: number) => patch({ [`${prefix}size`]: String(next), [`${prefix}page`]: null }),
  };
}
