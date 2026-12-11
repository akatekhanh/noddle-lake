// Cell rendering rules of the results grid, kept pure for tests.
const NUMERIC = /^(nullable\()?(u?int\d*|float\d*|decimal|double|real|numeric|bigint|smallint|tinyint|integer|hugeint)/i;

/** Right-align and use tabular numerals for numeric column types. */
export function isNumericType(type: string): boolean {
  return NUMERIC.test(type.trim());
}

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

export function toTsv(columns: { name: string }[], rows: unknown[][]): string {
  const lines = [columns.map((c) => tsvField(c.name)).join("\t"), ...rows.map((row) => row.map(tsvField).join("\t"))];
  return lines.join("\n");
}
