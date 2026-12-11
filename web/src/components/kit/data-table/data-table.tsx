"use client";

import { ArrowDown, ArrowUp } from "lucide-react";
import type { ReactNode } from "react";
import { Chip } from "../chip";
import { cn } from "../cn";
import { ErrorBanner } from "../error-banner";
import { Skeleton } from "../skeleton";
import { sortRows } from "./sort-rows";
import { TablePager } from "./table-pager";
import type { Column, SortState } from "./types";
import { PAGE_SIZES, useTableUrlState } from "./use-table-url-state";

type Props<T> = {
  "aria-label": string;
  columns: Column<T>[];
  /** undefined while the first load runs (skeleton rows). */
  rows: T[] | undefined;
  rowKey: (row: T) => string;
  error?: unknown;
  onRetry?: () => void;
  /** Rendered when rows is empty: an EmptyState with the right kind. */
  empty: ReactNode;
  onRowClick?: (row: T) => void;
  /** URL param prefix for page/size/sort; needed when two tables share a page. */
  urlPrefix?: string;
  defaultSort?: SortState;
};

const HIDE = { sm: "hidden sm:table-cell", md: "hidden md:table-cell" };

/**
 * Dense table for the main scroll container: sticky header, client sorting,
 * paging synced to the URL, skeleton rows, flag chips under a cell, and only
 * the `flex` column wrapping. Keep it at six columns or fewer.
 */
export function DataTable<T>({ columns, rows, rowKey, error, onRetry, empty, onRowClick, urlPrefix = "", defaultSort = null, ...aria }: Props<T>) {
  const state = useTableUrlState(urlPrefix, defaultSort);
  const sorted = rows ? sortRows(rows, columns, state.sort) : undefined;
  const pages = sorted ? Math.max(1, Math.ceil(sorted.length / state.size)) : 1;
  const page = Math.min(state.page, pages);
  const visible = sorted?.slice((page - 1) * state.size, page * state.size);

  if (error && !rows) return <ErrorBanner error={error} onRetry={onRetry} />;
  if (rows && rows.length === 0) return <>{empty}</>;

  const toggleSort = (id: string) => {
    const current = state.sort?.id === id ? state.sort : null;
    state.setSort(current ? (current.desc ? null : { id, desc: true }) : { id, desc: false });
  };

  return (
    <div>
      <table aria-label={aria["aria-label"]} className="w-full border-separate border-spacing-0 text-[13px]">
        <thead>
          <tr>
            {columns.map((column) => {
              const active = state.sort?.id === column.id ? state.sort : null;
              return (
                <th
                  key={column.id}
                  scope="col"
                  aria-sort={active ? (active.desc ? "descending" : "ascending") : undefined}
                  className={cn(
                    "sticky top-0 z-10 h-8 bg-background px-3 text-[10px] font-semibold tracking-wider whitespace-nowrap text-muted uppercase shadow-[inset_0_-1px_0_var(--color-parchment)]",
                    column.numeric ? "text-right" : "text-left",
                    column.flex ? "w-full" : "w-px",
                    column.hideBelow && HIDE[column.hideBelow],
                  )}
                >
                  {column.sortValue ? (
                    <button type="button" onClick={() => toggleSort(column.id)} className="inline-flex items-center gap-1 uppercase hover:text-ink">
                      {column.header}
                      {active ? (
                        active.desc ? <ArrowDown aria-hidden className="size-3 text-ochre" /> : <ArrowUp aria-hidden className="size-3 text-ochre" />
                      ) : null}
                    </button>
                  ) : (
                    column.header
                  )}
                </th>
              );
            })}
          </tr>
        </thead>
        <tbody>
          {visible
            ? visible.map((row) => (
                <tr
                  key={rowKey(row)}
                  onClick={onRowClick ? () => onRowClick(row) : undefined}
                  onKeyDown={onRowClick ? (event) => event.key === "Enter" && onRowClick(row) : undefined}
                  tabIndex={onRowClick ? 0 : undefined}
                  className={cn(onRowClick && "cursor-pointer hover:bg-parchment/40 focus-visible:bg-parchment/40")}
                >
                  {columns.map((column) => (
                    <td
                      key={column.id}
                      className={cn(
                        "border-b border-parchment px-3 py-2 align-top",
                        column.numeric && "text-right tabular-nums",
                        column.flex ? "break-words" : "whitespace-nowrap",
                        column.hideBelow && HIDE[column.hideBelow],
                      )}
                    >
                      {column.cell(row)}
                      {column.flags ? <FlagChips flags={column.flags(row)} /> : null}
                    </td>
                  ))}
                </tr>
              ))
            : Array.from({ length: 5 }, (_, index) => (
                <tr key={index} data-skeleton>
                  {columns.map((column) => (
                    <td key={column.id} className={cn("border-b border-parchment px-3 py-2.5", column.hideBelow && HIDE[column.hideBelow])}>
                      <Skeleton className={column.flex ? "h-3.5 w-3/4" : "h-3.5 w-16"} />
                    </td>
                  ))}
                </tr>
              ))}
        </tbody>
      </table>
      {sorted && sorted.length > PAGE_SIZES[0] ? (
        <div className="border-t border-parchment px-3 py-2">
          <TablePager page={page} size={state.size} total={sorted.length} onPage={state.setPage} onSize={state.setSize} />
        </div>
      ) : null}
    </div>
  );
}

function FlagChips({ flags }: { flags: string[] }) {
  if (flags.length === 0) return null;
  return (
    <div className="mt-1 flex flex-wrap gap-1">
      {flags.map((flag) => (
        <Chip key={flag}>{flag}</Chip>
      ))}
    </div>
  );
}
