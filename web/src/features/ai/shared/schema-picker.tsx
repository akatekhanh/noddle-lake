"use client";

import { Select } from "@/components/kit";
import { useCatalogs } from "@/features/catalog/queries";
import { usePickerSchemas } from "@/features/oltp/queries";

export type SchemaRef = { catalog: string; schema: string };

type Props = { id: string; label: string; value: SchemaRef; onChange: (next: SchemaRef) => void; error?: string | null; hint?: string };

/** catalog > schema of the lake, for where a new catalog object goes. */
export function SchemaPicker({ id, label, value, onChange, error, hint }: Props) {
  const catalogs = useCatalogs();
  const schemas = usePickerSchemas(value.catalog);
  return (
    <fieldset className="flex flex-col gap-1">
      <legend className="mb-1 text-xs font-medium text-foreground">{label}</legend>
      <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
        <Select
          id={`${id}-catalog`}
          aria-label={`${label} catalog`}
          value={value.catalog}
          onValueChange={(catalog) => onChange({ catalog, schema: "" })}
          placeholder={catalogs.isPending ? "Loading..." : "Pick a catalog"}
          options={(catalogs.data ?? []).filter((c) => c.name !== "system").map((c) => ({ value: c.name, label: c.name }))}
        />
        <Select
          id={`${id}-schema`}
          aria-label={`${label} schema`}
          value={value.schema}
          disabled={value.catalog === ""}
          onValueChange={(schema) => onChange({ ...value, schema })}
          placeholder={value.catalog === "" ? "Pick the catalog first" : schemas.isLoading ? "Loading..." : "Pick a schema"}
          options={(schemas.data ?? []).map((s) => ({ value: s.name, label: s.name }))}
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
