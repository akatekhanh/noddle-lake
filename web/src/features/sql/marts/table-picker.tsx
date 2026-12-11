"use client";

import { Field, Select } from "@/components/kit";
import { useCatalogs } from "@/features/catalog/queries";
import { usePickerSchemas, usePickerTables } from "../queries";

export type TableChoice = { catalog: string; schema: string; table: string };

type Props = { value: TableChoice; onChange: (next: TableChoice) => void; error?: string | null };

type ListState = { ready: boolean; loading: boolean; empty: boolean };

function placeholder(what: string, { ready, loading, empty }: ListState): string {
  if (!ready) return "Pick the level above first";
  if (loading) return "Loading...";
  return empty ? `No ${what}s` : `Pick a ${what}`;
}

/** catalog > schema > table, listed through the Unity Catalog API. */
export function TablePicker({ value, onChange, error }: Props) {
  const catalogs = useCatalogs();
  const schemas = usePickerSchemas(value.catalog);
  const tables = usePickerTables(value.catalog, value.schema);
  return (
    <div className="flex flex-col gap-3">
      <Field id="mart-catalog" label="Catalog">
        <Select
          id="mart-catalog"
          aria-label="Source catalog"
          value={value.catalog}
          onValueChange={(catalog) => onChange({ catalog, schema: "", table: "" })}
          placeholder={placeholder("catalog", { ready: true, loading: catalogs.isPending, empty: catalogs.data?.length === 0 })}
          options={(catalogs.data ?? []).map((c) => ({ value: c.name, label: c.name }))}
        />
      </Field>
      <Field id="mart-schema" label="Schema">
        <Select
          id="mart-schema"
          aria-label="Source schema"
          value={value.schema}
          disabled={value.catalog === ""}
          onValueChange={(schema) => onChange({ ...value, schema, table: "" })}
          placeholder={placeholder("schema", { ready: value.catalog !== "", loading: schemas.isLoading, empty: schemas.data?.length === 0 })}
          options={(schemas.data ?? []).map((s) => ({ value: s.name, label: s.name }))}
        />
      </Field>
      <Field id="mart-table" label="Table" error={error} hint="An Iceberg table with at least one snapshot; you need MANAGE on it.">
        <Select
          id="mart-table"
          aria-label="Source table"
          value={value.table}
          disabled={value.schema === ""}
          onValueChange={(table) => onChange({ ...value, table })}
          placeholder={placeholder("table", { ready: value.schema !== "", loading: tables.isLoading, empty: tables.data?.length === 0 })}
          options={(tables.data ?? []).map((t) => ({ value: t.name, label: t.name }))}
        />
      </Field>
    </div>
  );
}
