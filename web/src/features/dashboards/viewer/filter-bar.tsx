"use client";

import { useQuery } from "@tanstack/react-query";
import { Input, Select } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { DashboardFilter, Definition } from "../api";
import { runStatement } from "../run-dataset";
import { filterOptionsRequest, filterValue, requestKey, type FilterValues } from "../statement";

// The global filters, in one row above the charts (they scope every widget
// of their datasets). A field filter lists its column's distinct values
// (a query run as the viewer, like any dataset); a parameter filter takes
// a typed value. Clearing a filter falls back to "All" / the default.

const ALL = "__all__";

function parameterType(def: Definition, f: DashboardFilter): string {
  for (const name of f.datasets) {
    const p = def.datasets.find((d) => d.name === name)?.parameters?.find((x) => x.name === f.parameter);
    if (p) return p.type;
  }
  return "string";
}

function FieldFilter({ def, filter, values, onChange, source }: FilterProps) {
  const { workspace } = useWorkspaceRoute();
  const request = filterOptionsRequest(def, filter, values);
  const options = useQuery({
    queryKey: ["dashboards", workspace.name, source.dashboardId, source.version, "filter", filter.id, request ? requestKey(request) : null],
    queryFn: ({ signal }) => runStatement(workspace.name, def.warehouse_id!, request!, signal),
    enabled: Boolean(def.warehouse_id) && request !== null,
    staleTime: 5 * 60_000,
    retry: false,
  });
  const current = filterValue(filter, values);
  const listed = (options.data?.rows ?? []).map((r) => (r[0] === null || r[0] === undefined ? "" : String(r[0]))).filter((v) => v !== "");
  const all = current !== null && !listed.includes(current) ? [current, ...listed] : listed;
  return (
    <Select
      aria-label={filter.title || filter.column || filter.id}
      size="sm"
      className="w-44"
      value={current ?? ALL}
      onValueChange={(v) => onChange(filter.id, v === ALL ? null : v)}
      options={[{ value: ALL, label: "All" }, ...all.map((v) => ({ value: v, label: v }))]}
      disabled={options.isError}
    />
  );
}

type FilterProps = {
  def: Definition;
  filter: DashboardFilter;
  values: FilterValues;
  onChange: (id: string, value: string | null) => void;
  source: { dashboardId: string; version: string };
};

function ParameterFilter({ def, filter, values, onChange }: FilterProps) {
  const type = parameterType(def, filter);
  const inputType = type === "date" ? "date" : type === "long" || type === "double" ? "number" : "text";
  const current = filterValue(filter, values);
  return (
    <Input
      aria-label={filter.title || filter.parameter || filter.id}
      compact
      className="w-40"
      type={inputType}
      value={current ?? ""}
      placeholder={filter.default ?? ""}
      onChange={(e) => onChange(filter.id, e.target.value === "" ? null : e.target.value)}
    />
  );
}

export function FilterBar({ def, values, onChange, source }: Omit<FilterProps, "filter">) {
  const filters = def.filters ?? [];
  if (filters.length === 0) return null;
  return (
    <div role="group" aria-label="Filters" className="mb-3 flex flex-wrap items-end gap-3">
      {filters.map((f) => (
        <div key={f.id} className="flex flex-col gap-1">
          <span className="caps">{f.title || f.column || f.parameter || f.id}</span>
          {f.kind === "field" ? (
            <FieldFilter def={def} filter={f} values={values} onChange={onChange} source={source} />
          ) : (
            <ParameterFilter def={def} filter={f} values={values} onChange={onChange} source={source} />
          )}
        </div>
      ))}
    </div>
  );
}
