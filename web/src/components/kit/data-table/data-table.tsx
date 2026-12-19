"use client";

import type { ReactNode } from "react";
import { cn } from "../cn";
import { ErrorBanner } from "../error-banner";
import { Skeleton } from "../skeleton";
import { sortRows } from "./sort-rows";
import { BodyCell, CELL_PAD, HeaderCell, HIDE, SelectCheck, TH } from "./table-parts";
import { TablePager } from "./table-pager";
import type { Column, SortState, TableDensity, TableSelection } from "./types";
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
  /** compact: 32px rows for long operational lists; default: 36px. */
  density?: TableDensity;
  /** Per-row actions (icon buttons, a MenuButton) shown on row hover or focus, always on touch screens. */
  rowActions?: (row: T) => ReactNode;
  /** Checkbox column; the header box selects the visible page. */
  selection?: TableSelection;
  /** Key of the row whose detail is open (highlighted with accent-soft). */
  activeKey?: string | null;
  /** false: no client paging (short lists, or a server-paged list with LoadMore). */
  paged?: boolean;
  /** A background refetch is running: a thin bar over the header, rows stay. */
  fetching?: boolean;
  /** Skeleton rows while loading (default 5). */
  skeletonRows?: number;
};

/**
 * Dense table for the main scroll container: sticky header, client sorting,
 * paging synced to the URL, skeleton rows, flag chips under a cell, row
 * hover actions, selection, and only the `flex` column wrapping. Keep it at
 * six columns or fewer.
 */
export function DataTable<T>({
  columns,
  rows,
  rowKey,
  error,
  onRetry,
  empty,
  onRowClick,
  urlPrefix = "",
  defaultSort = null,
  density = "default",
  rowActions,
  selection,
  activeKey = null,
  paged = true,
  fetching = false,
  skeletonRows = 5,
  ...aria
}: Props<T>) {
  const state = useTableUrlState(urlPrefix, defaultSort);
  const sorted = rows ? sortRows(rows, columns, state.sort) : undefined;
  const size = paged ? state.size : Number.MAX_SAFE_INTEGER;
  const pages = sorted ? Math.max(1, Math.ceil(sorted.length / size)) : 1;
  const page = Math.min(state.page, pages);
  const visible = paged ? sorted?.slice((page - 1) * size, page * size) : sorted;

  if (error && !rows) return <ErrorBanner error={error} onRetry={onRetry} />;
  if (rows && rows.length === 0) return <>{empty}</>;

  const toggleSort = (id: string) => {
    const current = state.sort?.id === id ? state.sort : null;
    state.setSort(current ? (current.desc ? null : { id, desc: true }) : { id, desc: false });
  };

  const selected = new Set(selection?.selected ?? []);
  const visibleKeys = visible?.map(rowKey) ?? [];
  const pageSelected = visibleKeys.filter((key) => selected.has(key)).length;
  const selectPage = (checked: boolean) => {
    if (!selection) return;
    const next = new Set(selected);
    for (const key of visibleKeys) {
      if (checked) next.add(key);
      else next.delete(key);
    }
    selection.onChange([...next]);
  };
  const selectRow = (key: string, checked: boolean) => {
    if (!selection) return;
    selection.onChange(checked ? [...selected, key] : [...selected].filter((k) => k !== key));
  };

  return (
    <div className="relative">
      {fetching ? (
        <div role="progressbar" aria-label="Refreshing" className="absolute inset-x-0 top-0 z-20 h-0.5 overflow-hidden">
          <span className="block h-full w-full animate-shimmer bg-accent" />
        </div>
      ) : null}
      <table aria-label={aria["aria-label"]} aria-busy={!visible || fetching || undefined} className="w-full border-separate border-spacing-0 text-body">
        <thead>
          <tr>
            {selection ? (
              <th scope="col" className={cn(TH, "w-px pr-0")}>
                <SelectCheck
                  label="Select all rows on this page"
                  checked={visibleKeys.length > 0 && pageSelected === visibleKeys.length}
                  indeterminate={pageSelected > 0 && pageSelected < visibleKeys.length}
                  onChange={selectPage}
                />
              </th>
            ) : null}
            {columns.map((column) => (
              <HeaderCell key={column.id} column={column} sort={state.sort} onSort={toggleSort} />
            ))}
            {rowActions ? (
              <th scope="col" className={cn(TH, "w-px")}>
                <span className="sr-only">Actions</span>
              </th>
            ) : null}
          </tr>
        </thead>
        <tbody>
          {visible
            ? visible.map((row) => {
                const key = rowKey(row);
                const isSelected = selected.has(key);
                return (
                  <tr
                    key={key}
                    onClick={onRowClick ? () => onRowClick(row) : undefined}
                    onKeyDown={onRowClick ? (event) => event.key === "Enter" && event.target === event.currentTarget && onRowClick(row) : undefined}
                    tabIndex={onRowClick ? 0 : undefined}
                    aria-selected={selection || activeKey !== null ? isSelected || key === activeKey : undefined}
                    data-active={key === activeKey || undefined}
                    className={cn(
                      "group/row",
                      "transition-colors",
                      key === activeKey || isSelected ? "bg-accent-soft" : (onRowClick || rowActions) && "hover:bg-subtle/70",
                      onRowClick && "cursor-pointer focus-visible:bg-subtle focus-visible:outline-offset-[-2px]",
                    )}
                  >
                    {selection ? (
                      <td className={cn("w-px border-b border-border/70 pr-0 pl-4 align-top group-last/row:border-b-0", CELL_PAD[density])}>
                        <SelectCheck label={`Select ${key}`} checked={isSelected} onChange={(checked) => selectRow(key, checked)} />
                      </td>
                    ) : null}
                    {columns.map((column) => (
                      <BodyCell key={column.id} column={column} row={row} density={density} />
                    ))}
                    {rowActions ? (
                      <td className="w-px border-b border-border/70 py-0 pr-3 pl-2 text-right align-middle whitespace-nowrap group-last/row:border-b-0">
                        <div
                          onClick={(event) => event.stopPropagation()}
                          onKeyDown={(event) => event.stopPropagation()}
                          className="inline-flex items-center gap-0.5 opacity-0 group-focus-within/row:opacity-100 group-hover/row:opacity-100 focus-within:opacity-100 [@media(hover:none)]:opacity-100"
                        >
                          {rowActions(row)}
                        </div>
                      </td>
                    ) : null}
                  </tr>
                );
              })
            : Array.from({ length: skeletonRows }, (_, index) => (
                <tr key={index} data-skeleton>
                  {selection ? <td className="border-b border-border/70" /> : null}
                  {columns.map((column) => (
                    <td key={column.id} className={cn("border-b border-border/70 px-3 first:pl-4 last:pr-4", CELL_PAD[density], column.hideBelow && HIDE[column.hideBelow])}>
                      <Skeleton className={cn("my-[3px] h-3.5", column.flex ? "w-3/4" : column.numeric ? "ml-auto w-10" : "w-16", index % 2 === 1 && "opacity-70")} />
                    </td>
                  ))}
                  {rowActions ? <td className="border-b border-border/70" /> : null}
                </tr>
              ))}
        </tbody>
      </table>
      {paged && sorted && sorted.length > PAGE_SIZES[0] ? (
        <div className="border-t border-border bg-background px-4 py-1.5">
          <TablePager page={page} size={state.size} total={sorted.length} onPage={state.setPage} onSize={state.setSize} />
        </div>
      ) : null}
    </div>
  );
}
