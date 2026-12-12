// Cell rendering and export rules of the results grid, kept pure for tests.
export { isNumericType } from "./column-types";

/** Text shown in a cell; null is rendered separately as a NULL marker. */
export function cellText(value: unknown): string {
  if (typeof value === "string") return value;
  if (typeof value === "number" || typeof value === "boolean" || typeof value === "bigint") return String(value);
  return JSON.stringify(value);
}

/**
 * One TSV field, safe to paste into a spreadsheet: tabs and line breaks
 * become spaces, NULL becomes empty, and text that a spreadsheet would read
 * as a formula (=, +, -, @) gets a leading apostrophe.
 */
export function tsvField(value: unknown): string {
  if (value === null || value === undefined) return "";
  const text = cellText(value).replace(/[\t\r\n]+/g, " ");
  return typeof value === "string" && /^[=+\-@]/.test(text) ? `'${text}` : text;
}

/** Characters a cell shows before the rest is cut (the full value opens in the value panel). */
export const CELL_PREVIEW = 200;

/** True when the cell's text is long or multi-line enough to deserve the value panel. */
export function needsPanel(value: unknown): boolean {
  if (value === null || value === undefined) return false;
  if (typeof value === "object") return true;
  const text = cellText(value);
  return text.length > 60 || /[\r\n]/.test(text);
}

/** Single-line preview of a cell for the grid. */
export function cellPreview(value: unknown): string {
  const text = cellText(value).replace(/\s*[\r\n]+\s*/g, " ");
  return text.length > CELL_PREVIEW ? `${text.slice(0, CELL_PREVIEW)}...` : text;
}

/** Full value for the value panel: nested values pretty-printed as JSON. */
export function cellFull(value: unknown): string {
  if (value === null || value === undefined) return "NULL";
  if (typeof value === "object") return JSON.stringify(value, null, 2);
  return cellText(value);
}

export function toTsv(columns: { name: string }[], rows: unknown[][]): string {
  const lines = [columns.map((c) => tsvField(c.name)).join("\t"), ...rows.map((row) => row.map(tsvField).join("\t"))];
  return lines.join("\n");
}

/**
 * One CSV field (RFC 4180): quoted when it holds a comma, quote or line
 * break, with the same formula guard as TSV. NULL becomes empty.
 */
export function csvField(value: unknown): string {
  if (value === null || value === undefined) return "";
  let text = cellText(value);
  if (typeof value === "string" && /^[=+\-@]/.test(text)) text = `'${text}`;
  return /[",\r\n]/.test(text) ? `"${text.replaceAll('"', '""')}"` : text;
}

export function toCsv(columns: { name: string }[], rows: unknown[][]): string {
  const lines = [columns.map((c) => csvField(c.name)).join(","), ...rows.map((row) => row.map(csvField).join(","))];
  return lines.join("\r\n");
}

/**
 * The result as JSON: one object per row keyed by column name. A repeated
 * column name gets a suffix (`id`, `id_2`) so no value is lost.
 */
export function toJson(columns: { name: string }[], rows: unknown[][]): string {
  const seen = new Map<string, number>();
  const keys = columns.map((column) => {
    const count = (seen.get(column.name) ?? 0) + 1;
    seen.set(column.name, count);
    return count === 1 ? column.name : `${column.name}_${count}`;
  });
  const objects = rows.map((row) => Object.fromEntries(keys.map((key, index) => [key, row[index] ?? null])));
  return JSON.stringify(objects, null, 2);
}
