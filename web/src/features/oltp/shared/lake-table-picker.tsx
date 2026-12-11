"use client";

import { Select } from "@/components/kit";
import { useCatalogs } from "@/features/catalog/queries";
import { usePickerSchemas, usePickerTables } from "../queries";

export type LakeTable = { catalog: string; schema: string; table: string };

export const NO_TABLE: LakeTable = { catalog: "", schema: "", table: "" };

export function lakeTableName(value: LakeTable): string {
  return value.table ? `${value.catalog}.${value.schema}.${value.table}` : "";
}

type Props = {
  /** Prefix for control ids (two pickers never share a page, but keep ids unique). */
  id: string;
  label: string;
  value: LakeTable;
  onChange: (next: LakeTable) => void;
  hint?: string;
  error?: string | null;
};

function placeholder(what: string, ready: boolean, loading: boolean, empty: boolean): string {
  if (!ready) return "Pick the level above first";
  if (loading) return "Loading...";
  return empty ? `No ${what}s` : `Pick a ${what}`;
}

/** catalog > schema > table of the lake, listed through the Unity Catalog API. */
export function LakeTablePicker({ id, label, value, onChange, hint, error }: Props) {
  const catalogs = useCatalogs();
  const schemas = usePickerSchemas(value.catalog);
  const tables = usePickerTables(value.catalog, value.schema);
  return (
    <fieldset className="flex flex-col gap-2">
      <legend className="mb-1 text-xs font-medium text-foreground">{label}</legend>
      <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
        <Select
          id={`${id}-catalog`}
          aria-label={`${label} catalog`}
          value={value.catalog}
          onValueChange={(catalog) => onChange({ catalog, schema: "", table: "" })}
          placeholder={placeholder("catalog", true, catalogs.isPending, catalogs.data?.length === 0)}
          options={(catalogs.data ?? []).map((c) => ({ value: c.name, label: c.name }))}
        />
        <Select
          id={`${id}-schema`}
          aria-label={`${label} schema`}
          value={value.schema}
          disabled={value.catalog === ""}
          onValueChange={(schema) => onChange({ ...value, schema, table: "" })}
          placeholder={placeholder("schema", value.catalog !== "", schemas.isLoading, schemas.data?.length === 0)}
          options={(schemas.data ?? []).map((s) => ({ value: s.name, label: s.name }))}
        />
        <Select
          id={`${id}-table`}
          aria-label={`${label} table`}
          value={value.table}
          disabled={value.schema === ""}
          onValueChange={(table) => onChange({ ...value, table })}
          placeholder={placeholder("table", value.schema !== "", tables.isLoading, tables.data?.length === 0)}
          options={(tables.data ?? []).map((t) => ({ value: t.name, label: t.name }))}
        />
      </div>
      {error ? (
        <p role="alert" className="text-xs text-destructive">
          {error}
        </p>
      ) : hint ? (
        <p className="text-xs text-muted">{hint}</p>
      ) : null}
    </fieldset>
  );
}
