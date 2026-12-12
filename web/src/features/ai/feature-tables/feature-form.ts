import type { CreateFeatureTable } from "@/lib/api/endpoints/ai";

// The create-feature-table form as plain data (business-spec
// ai.feature_tables): a catalog table with a primary key and optionally a
// timestamp key for point-in-time lookups.

export const COLUMN_TYPES = ["string", "long", "int", "double", "float", "boolean", "date", "timestamp", "decimal(18,2)", "array<float>"] as const;

export type ColumnDraft = { key: string; name: string; type: string };

export type FeatureForm = {
  catalog: string;
  schema: string;
  name: string;
  columns: ColumnDraft[];
  primaryKeys: string[];
  timestampKey: string;
  comment: string;
};

let next = 0;
export function newColumn(name = "", type = "string"): ColumnDraft {
  next += 1;
  return { key: `c${next}`, name, type };
}

export function initialFeatureForm(): FeatureForm {
  return { catalog: "", schema: "", name: "", columns: [newColumn("id", "long"), newColumn()], primaryKeys: ["id"], timestampKey: "", comment: "" };
}

const IDENT = /^[A-Za-z_][A-Za-z0-9_]{0,127}$/;

export type FeatureErrors = Partial<Record<"location" | "name" | "columns" | "primaryKeys" | "timestampKey", string>>;

export function namedColumns(form: FeatureForm): string[] {
  return form.columns.map((c) => c.name.trim()).filter(Boolean);
}

export function validateFeature(form: FeatureForm): FeatureErrors {
  const errors: FeatureErrors = {};
  if (form.catalog === "" || form.schema === "") errors.location = "Pick the catalog and schema the table goes in.";
  if (!IDENT.test(form.name.trim())) errors.name = "Letters, digits and underscores, starting with a letter or underscore.";
  const names = namedColumns(form);
  const bad = form.columns.find((c) => c.name.trim() !== "" && !IDENT.test(c.name.trim()));
  const dup = names.find((n, i) => names.findIndex((m) => m.toLowerCase() === n.toLowerCase()) !== i);
  if (names.length === 0) errors.columns = "Add at least one column.";
  else if (bad) errors.columns = `${bad.name.trim()} is not a valid column name.`;
  else if (dup) errors.columns = `Column ${dup} appears twice.`;
  const keys = form.primaryKeys.filter((k) => names.includes(k));
  if (keys.length === 0) errors.primaryKeys = "Pick at least one primary key column.";
  if (form.timestampKey !== "") {
    if (!names.includes(form.timestampKey)) errors.timestampKey = "The timestamp key must be one of the columns.";
    else if (keys.includes(form.timestampKey)) errors.timestampKey = "The timestamp key cannot also be a primary key column.";
  }
  return errors;
}

export function toFeatureBody(form: FeatureForm): CreateFeatureTable {
  const names = namedColumns(form);
  return {
    full_name: `${form.catalog}.${form.schema}.${form.name.trim()}`,
    primary_keys: form.primaryKeys.filter((k) => names.includes(k)),
    columns: form.columns.filter((c) => c.name.trim() !== "").map((c) => ({ name: c.name.trim(), type: c.type })),
    ...(form.timestampKey ? { timestamp_key: form.timestampKey } : {}),
    ...(form.comment.trim() ? { comment: form.comment.trim() } : {}),
  };
}
