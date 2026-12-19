"use client";

import { ArrowDown, ArrowUp, ArrowUpDown, Info } from "lucide-react";
import { useEffect, useRef } from "react";
import { Chip } from "../chip";
import { cn } from "../cn";
import { Tooltip } from "../tooltip";
import type { Column, SortState, TableDensity } from "./types";

export const HIDE = { sm: "hidden sm:table-cell", md: "hidden md:table-cell", lg: "hidden lg:table-cell" };

export const CELL_PAD: Record<TableDensity, string> = { compact: "py-[5px]", default: "py-[7px]" };

export function alignOf<T>(column: Column<T>): "left" | "right" | "center" {
  return column.align ?? (column.numeric ? "right" : "left");
}

const ALIGN = { left: "text-left", right: "text-right", center: "text-center" };
const JUSTIFY = { left: "justify-start", right: "justify-end", center: "justify-center" };

// Header row on the page background tone, so it reads as a band above the
// surface rows; the first and last cells get a wider gutter.
export const TH =
  "sticky top-0 z-10 h-th bg-background px-3 align-middle caps whitespace-nowrap shadow-[inset_0_-1px_0_var(--color-border)] first:pl-4 last:pr-4";

type HeaderProps<T> = { column: Column<T>; sort: SortState; onSort: (id: string) => void };

export function HeaderCell<T>({ column, sort, onSort }: HeaderProps<T>) {
  const active = sort?.id === column.id ? sort : null;
  const align = alignOf(column);
  const label = column.sortValue ? (
    <button
      type="button"
      onClick={() => onSort(column.id)}
      className={cn("group/sort -mx-1 inline-flex items-center gap-1 rounded px-1 uppercase transition-colors hover:text-ink", align === "right" && "flex-row-reverse", active && "text-ink")}
    >
      {column.header}
      {active ? (
        active.desc ? (
          <ArrowDown aria-hidden className="size-3 text-accent" />
        ) : (
          <ArrowUp aria-hidden className="size-3 text-accent" />
        )
      ) : (
        <ArrowUpDown aria-hidden className="size-3 opacity-0 group-hover/sort:opacity-60 group-focus-visible/sort:opacity-60" />
      )}
    </button>
  ) : (
    column.header
  );
  return (
    <th
      scope="col"
      aria-sort={active ? (active.desc ? "descending" : "ascending") : undefined}
      style={column.width ? { width: column.width } : undefined}
      className={cn(TH, ALIGN[align], column.flex ? "w-full" : !column.width && "w-px", column.hideBelow && HIDE[column.hideBelow])}
    >
      {column.headerHint ? (
        <span className={cn("inline-flex items-center gap-1", JUSTIFY[align])}>
          {label}
          <Tooltip content={column.headerHint}>
            <button type="button" aria-label={`About ${column.header}`} className="rounded text-muted hover:text-ink">
              <Info aria-hidden className="size-3" />
            </button>
          </Tooltip>
        </span>
      ) : (
        label
      )}
    </th>
  );
}

type CellProps<T> = { column: Column<T>; row: T; density: TableDensity };

export function BodyCell<T>({ column, row, density }: CellProps<T>) {
  return (
    <td
      className={cn(
        "border-b border-border/70 px-3 align-top first:pl-4 last:pr-4 group-last/row:border-b-0",
        CELL_PAD[density],
        ALIGN[alignOf(column)],
        column.numeric && "num",
        column.mono && "ident",
        column.flex ? "break-words" : "whitespace-nowrap",
        column.hideBelow && HIDE[column.hideBelow],
      )}
    >
      {column.cell(row)}
      {column.flags ? <FlagChips flags={column.flags(row)} /> : null}
    </td>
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

type CheckProps = { checked: boolean; indeterminate?: boolean; label: string; onChange: (checked: boolean) => void };

/** Row / page selection checkbox; clicks never reach the row's own click handler. */
export function SelectCheck({ checked, indeterminate = false, label, onChange }: CheckProps) {
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (ref.current) ref.current.indeterminate = indeterminate;
  }, [indeterminate]);
  return (
    <input
      ref={ref}
      type="checkbox"
      aria-label={label}
      checked={checked}
      onChange={(event) => onChange(event.target.checked)}
      onClick={(event) => event.stopPropagation()}
      onKeyDown={(event) => event.stopPropagation()}
      className="size-3.5 cursor-pointer align-middle"
    />
  );
}
