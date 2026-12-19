import type { ColumnInfo } from "@/lib/api/types";

// A first metric view definition drafted from a table's columns (business-spec
// metric_views): numeric columns become candidate measures (sum_<col>,
// avg_<col>), every other column a dimension, plus a row count. Id-like
// numeric columns (id, *_id) are keys, not quantities: they stay dimensions.
// The draft is a starting point the user edits; validateMetricView checks it.

const NUMERIC = new Set([
  "BYTE", "TINYINT", "SHORT", "SMALLINT", "INT", "INTEGER", "LONG", "BIGINT", "HUGEINT",
  "FLOAT", "REAL", "DOUBLE", "DECIMAL", "NUMERIC",
]);

/** Whether a column holds numbers (by type_name, else the leading word of type_text). */
export function isNumericColumn(column: Pick<ColumnInfo, "type_name" | "type_text">): boolean {
  const raw = (column.type_name || column.type_text || "").toUpperCase();
  const head = /^[A-Z]+/.exec(raw)?.[0] ?? "";
  return NUMERIC.has(head);
}

const isKey = (name: string) => /^(id|.*_id)$/i.test(name);

/** A SQL identifier as typed in an expression: bare when simple, else double-quoted. */
export function sqlIdent(name: string): string {
  return /^[A-Za-z_][A-Za-z0-9_]*$/.test(name) ? name : `"${name.replaceAll('"', '""')}"`;
}

/** A metric view field name from a column name: lowercase identifier characters only. */
export function fieldName(column: string): string {
  const name = column.toLowerCase().replace(/[^a-z0-9_]+/g, "_").replace(/^_+|_+$/g, "");
  if (name === "") return "field";
  return /^[0-9]/.test(name) ? `c_${name}` : name;
}

const PLAIN = /^[A-Za-z_][A-Za-z0-9_ .,()*<>=']*$/;
const YAML_WORDS = /^(true|false|yes|no|on|off|null|~)$/i;

/** A YAML scalar: plain when unambiguous, else double-quoted (JSON strings are valid YAML). */
export function yamlScalar(value: string): string {
  if (PLAIN.test(value) && !YAML_WORDS.test(value) && !value.endsWith(" ") && !value.includes(": ") && !value.includes(" #")) return value;
  return JSON.stringify(value);
}

type Field = { name: string; expr: string; comment?: string };

type DraftInput = {
  /** catalog.schema.table of the source. */
  source: string;
  columns: readonly Pick<ColumnInfo, "name" | "type_name" | "type_text" | "comment">[];
};

/** The parts of a draft, before rendering: dimensions and measures with unique names. */
export function draftFields({ columns }: Pick<DraftInput, "columns">): { dimensions: Field[]; measures: Field[] } {
  const used = new Set<string>(["count"]);
  const unique = (base: string) => {
    let name = base;
    for (let n = 2; used.has(name); n += 1) name = `${base}_${n}`;
    used.add(name);
    return name;
  };
  const dimensions: Field[] = [];
  const measures: Field[] = [{ name: "count", expr: "COUNT(*)", comment: "Number of rows" }];
  for (const column of columns) {
    if (!column.name) continue;
    const ref = `source.${sqlIdent(column.name)}`;
    if (isNumericColumn(column) && !isKey(column.name)) {
      const base = fieldName(column.name);
      measures.push({ name: unique(`sum_${base}`), expr: `SUM(${ref})`, comment: `Sum of ${column.name}` });
      measures.push({ name: unique(`avg_${base}`), expr: `AVG(${ref})`, comment: `Average of ${column.name}` });
    } else {
      dimensions.push({ name: unique(fieldName(column.name)), expr: ref, ...(column.comment ? { comment: column.comment } : {}) });
    }
  }
  return { dimensions, measures };
}

function block(key: string, fields: Field[]): string[] {
  if (fields.length === 0) return [`${key}: []`];
  return [
    `${key}:`,
    ...fields.flatMap((f) => [
      `  - name: ${f.name}`,
      `    expr: ${yamlScalar(f.expr)}`,
      ...(f.comment ? [`    comment: ${yamlScalar(f.comment)}`] : []),
    ]),
  ];
}

/** The YAML draft of a metric view over one table. */
export function draftDefinition(input: DraftInput): string {
  const { dimensions, measures } = draftFields(input);
  return [`version: 0.1`, `source: ${yamlScalar(input.source)}`, ...block("dimensions", dimensions), ...block("measures", measures)].join("\n") + "\n";
}

/** Default name of a metric view over `table`. */
export function draftName(table: string): string {
  return `${fieldName(table)}_metrics`;
}
