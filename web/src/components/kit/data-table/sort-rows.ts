import type { Column, SortState } from "./types";

export function sortRows<T>(rows: T[], columns: Column<T>[], sort: SortState): T[] {
  const column = sort ? columns.find((c) => c.id === sort.id && c.sortValue) : undefined;
  if (!sort || !column?.sortValue) return rows;
  const value = column.sortValue;
  const sorted = [...rows].sort((a, b) => {
    const left = value(a);
    const right = value(b);
    if (typeof left === "number" && typeof right === "number") return left - right;
    return String(left).localeCompare(String(right), undefined, { numeric: true, sensitivity: "base" });
  });
  return sort.desc ? sorted.reverse() : sorted;
}
