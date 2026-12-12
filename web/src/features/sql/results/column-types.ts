// Column type families of a result set. The warehouse (DuckDB) reports SQL
// names (INTEGER, DECIMAL(4,2), VARCHAR, TIMESTAMP, LIST, STRUCT), the
// serving engine reports its own (Int64, Nullable(String), DateTime,
// Array(UInt8)) and Unity Catalog columns carry type_text (int, string,
// decimal(4, 2)). One family per column drives the header icon, alignment
// and how a value is shown.

export type TypeFamily = "number" | "text" | "datetime" | "boolean" | "binary" | "nested" | "null" | "other";

export const FAMILY_LABEL: Record<TypeFamily, string> = {
  number: "Number",
  text: "Text",
  datetime: "Date and time",
  boolean: "Boolean",
  binary: "Binary",
  nested: "Nested (JSON, struct, list or map)",
  null: "Always NULL",
  other: "Other",
};

const WRAPPERS = /^(nullable|lowcardinality)\((.*)\)$/i;

/** The type without Nullable(...) / LowCardinality(...) wrappers, trimmed. */
export function baseType(type: string): string {
  let current = type.trim();
  for (let match = WRAPPERS.exec(current); match; match = WRAPPERS.exec(current)) current = match[2]!.trim();
  return current;
}

const RULES: [TypeFamily, RegExp][] = [
  ["null", /^(null|nothing|void)$/i],
  ["nested", /^(list|array|struct|map|union|json|variant|tuple|object|nested|row)\b|\[\]$/i],
  ["boolean", /^(bool|boolean)$/i],
  ["binary", /^(blob|binary|bytea|varbinary|bytes|bit|bitstring)\b/i],
  ["datetime", /^(date|time|timestamp|datetime|interval|timestamptz|timetz)/i],
  [
    "number",
    /^(u?int\d*|u?tinyint|u?smallint|u?bigint|u?integer|hugeint|uhugeint|long|short|byte|float\d*|double|real|decimal|numeric|number)\b/i,
  ],
  ["text", /^(varchar|char|character|text|string|bpchar|uuid|enum|fixedstring|name|ipv[46])\b/i],
];

/** The family of a column type; "other" when it is not recognised. */
export function typeFamily(type: string | null | undefined): TypeFamily {
  if (!type) return "other";
  const base = baseType(type);
  for (const [family, pattern] of RULES) if (pattern.test(base)) return family;
  return "other";
}

/** Right-align and use tabular numerals for numeric column types. */
export function isNumericType(type: string): boolean {
  return typeFamily(type) === "number";
}
