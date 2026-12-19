"use client";

import { Plus, Trash2 } from "lucide-react";
import { Button, Checkbox, EmptyState, Field, Input, Select } from "@/components/kit";
import type { DashboardFilter, Definition } from "../api";
import { IDENTIFIER, nextId } from "../model";
import { removeFilter, setFilter } from "./draft";

// Global filters of the draft. A field filter narrows its datasets to rows
// whose column equals the chosen value; a parameter filter sets a parameter
// its datasets declare. Either way the value is bound, never spliced.

function FilterForm({ def, filter, onChange }: { def: Definition; filter: DashboardFilter; onChange: (def: Definition) => void }) {
  const put = (patch: Partial<DashboardFilter>) => onChange(setFilter(def, filter.id, { ...filter, ...patch }));
  const target = filter.kind === "field" ? filter.column : filter.parameter;
  const params = [...new Set(def.datasets.flatMap((d) => (d.parameters ?? []).map((p) => p.name)))];
  return (
    <section aria-label={`Filter ${filter.title || filter.id}`} className="flex flex-col gap-3 rounded-lg border border-border bg-surface p-3">
      <div className="grid gap-3 sm:grid-cols-3">
        <Field id={`f-${filter.id}-title`} label="Label">
          <Input id={`f-${filter.id}-title`} value={filter.title ?? ""} onChange={(e) => put({ title: e.target.value || null })} />
        </Field>
        <Field id={`f-${filter.id}-kind`} label="Kind">
          <Select
            id={`f-${filter.id}-kind`}
            aria-label={`Kind of ${filter.title || filter.id}`}
            value={filter.kind}
            onValueChange={(v) => put({ kind: v as DashboardFilter["kind"], column: null, parameter: null })}
            options={[
              { value: "field", label: "Field (column equals)" },
              { value: "parameter", label: "Parameter" },
            ]}
          />
        </Field>
        {filter.kind === "field" ? (
          <Field id={`f-${filter.id}-column`} label="Column" error={target && !IDENTIFIER.test(target) ? "An identifier column (alias it in the SQL if needed)." : null}>
            <Input id={`f-${filter.id}-column`} mono value={filter.column ?? ""} onChange={(e) => put({ column: e.target.value || null })} />
          </Field>
        ) : (
          <Field id={`f-${filter.id}-param`} label="Parameter">
            <Select id={`f-${filter.id}-param`} aria-label={`Parameter of ${filter.title || filter.id}`} value={filter.parameter ?? ""} placeholder="Choose a parameter" onValueChange={(v) => put({ parameter: v })} options={params.map((p) => ({ value: p, label: p }))} />
          </Field>
        )}
      </div>
      <fieldset className="flex flex-wrap gap-x-4 gap-y-1.5">
        <legend className="mb-1 text-xs font-medium text-ink">Datasets it filters</legend>
        {def.datasets.map((d) => (
          <Checkbox
            key={d.name}
            id={`f-${filter.id}-ds-${d.name}`}
            label={d.title || d.name}
            checked={filter.datasets.includes(d.name)}
            onChange={(e) => put({ datasets: e.target.checked ? [...filter.datasets, d.name] : filter.datasets.filter((n) => n !== d.name) })}
          />
        ))}
      </fieldset>
      <div className="flex items-end justify-between gap-3">
        <Field id={`f-${filter.id}-default`} label="Default value" optional>
          <Input id={`f-${filter.id}-default`} className="w-56" value={filter.default ?? ""} onChange={(e) => put({ default: e.target.value || null })} />
        </Field>
        <Button size="sm" variant="ghost" icon={Trash2} onClick={() => onChange(removeFilter(def, filter.id))}>
          Remove filter
        </Button>
      </div>
    </section>
  );
}

export function FiltersPanel({ def, onChange }: { def: Definition; onChange: (def: Definition) => void }) {
  const filters = def.filters ?? [];
  const add = () => {
    const id = nextId("filter", filters.map((f) => f.id));
    onChange(setFilter(def, null, { id, title: `Filter ${filters.length + 1}`, kind: "field", column: null, parameter: null, datasets: def.datasets[0] ? [def.datasets[0].name] : [], default: null }));
  };
  return (
    <div className="flex flex-col gap-3">
      {filters.length === 0 ? <EmptyState kind="no-data" bordered description="Filters sit in one row above the charts and scope every widget of the datasets they target." /> : null}
      {filters.map((f) => (
        <FilterForm key={f.id} def={def} filter={f} onChange={onChange} />
      ))}
      <div>
        <Button size="sm" icon={Plus} onClick={add} disabled={def.datasets.length === 0}>
          Add filter
        </Button>
      </div>
    </div>
  );
}
