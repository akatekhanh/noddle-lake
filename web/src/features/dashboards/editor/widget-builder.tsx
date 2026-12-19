"use client";

import { useState } from "react";
import { Button, Checkbox, Field, Input, Select, SlideOver, Textarea } from "@/components/kit";
import type { Agg, Definition, Encodings, Widget, WidgetType } from "../api";
import { WIDGET_LABEL, WIDGET_TYPES } from "../model";
import { useDatasetResult } from "../run-dataset";
import { datasetRequest } from "../statement";
import { SuggestChart } from "./suggest-chart";

// The widget builder: pick a dataset, a type and the fields it plots. The
// field lists come from the dataset's result columns (its draft query, run
// as the editor). A suggestion fills the same fields for review.

const AGGS: { value: Agg; label: string }[] = [
  { value: "none", label: "None (first value)" },
  { value: "sum", label: "Sum" },
  { value: "avg", label: "Average" },
  { value: "count", label: "Count rows" },
  { value: "min", label: "Minimum" },
  { value: "max", label: "Maximum" },
];
const NONE = "__none__";

type Props = {
  dashboardId: string;
  def: Definition;
  widget: Widget | null;
  onApply: (w: Widget) => void;
  onClose: () => void;
};

export function WidgetBuilder(props: Props) {
  return (
    <SlideOver open={props.widget !== null} onOpenChange={(open) => (open ? undefined : props.onClose())} title={props.widget ? `Widget ${props.widget.title || props.widget.id}` : "Widget"} width="md">
      {props.widget ? <BuilderForm key={props.widget.id} {...props} widget={props.widget} /> : null}
    </SlideOver>
  );
}

function BuilderForm({ dashboardId, def, widget, onApply, onClose }: Props & { widget: Widget }) {
  const [w, setW] = useState<Widget>(widget);
  const enc: Encodings = w.encodings ?? { agg: "none" };
  const setEnc = (patch: Partial<Encodings>) => setW((cur) => ({ ...cur, encodings: { agg: "none", ...cur.encodings, ...patch } }));
  const dataset = def.datasets.find((d) => d.name === w.dataset);
  const result = useDatasetResult({
    dashboardId,
    version: "draft",
    dataset: w.dataset ?? "",
    warehouseId: def.warehouse_id,
    request: dataset && w.type !== "text" ? datasetRequest(def, dataset, {}) : null,
  });
  const columns = result.data?.columns ?? [];
  const columnOptions = columns.map((c) => ({ value: c.name, label: c.name, hint: c.type }));
  const pick = (v: string) => (v === NONE ? null : v);
  const cartesian = w.type === "line" || w.type === "bar" || w.type === "area";

  return (
    <form
      className="flex flex-col gap-4"
      onSubmit={(e) => {
        e.preventDefault();
        onApply(w);
      }}
    >
      <Field id="widget-type" label="Type">
        <Select id="widget-type" aria-label="Type" value={w.type} onValueChange={(v) => setW({ ...w, type: v as WidgetType })} options={WIDGET_TYPES.map((t) => ({ value: t, label: WIDGET_LABEL[t] }))} />
      </Field>
      <Field id="widget-title" label="Title" optional>
        <Input id="widget-title" value={w.title ?? ""} onChange={(e) => setW({ ...w, title: e.target.value || null })} />
      </Field>
      {w.type === "text" ? (
        <Field id="widget-text" label="Text">
          <Textarea id="widget-text" rows={6} maxLength={4000} value={w.text ?? ""} onChange={(e) => setW({ ...w, text: e.target.value })} />
        </Field>
      ) : (
        <>
          <Field id="widget-dataset" label="Dataset" hint={def.datasets.length === 0 ? "Add a dataset first (Datasets tab)." : undefined}>
            <Select
              id="widget-dataset"
              aria-label="Dataset"
              value={w.dataset ?? ""}
              placeholder="Choose a dataset"
              onValueChange={(v) => setW({ ...w, dataset: v })}
              options={def.datasets.map((d) => ({ value: d.name, label: d.title || d.name }))}
            />
          </Field>
          {!def.warehouse_id ? <p className="text-xs text-muted">Pick a SQL warehouse (Settings tab) to load the dataset&apos;s columns.</p> : null}
          {result.isError ? <p className="text-xs text-muted">The dataset did not run; fix its SQL in the Datasets tab to list its columns.</p> : null}
          {cartesian || w.type === "pie" ? (
            <Field id="widget-x" label={w.type === "pie" ? "Slices by" : "X axis"}>
              <Select id="widget-x" aria-label={w.type === "pie" ? "Slices by" : "X axis"} value={enc.x ?? NONE} onValueChange={(v) => setEnc({ x: pick(v) })} options={[{ value: NONE, label: "None" }, ...columnOptions]} />
            </Field>
          ) : null}
          {w.type !== "table" ? (
            <fieldset className="flex flex-col gap-1.5">
              <legend className="mb-1 text-body font-medium text-ink">{w.type === "kpi" || w.type === "pie" ? "Value" : "Values"}</legend>
              {columns.length === 0 ? <p className="text-xs text-muted">No columns yet.</p> : null}
              {columns.map((c) => {
                const on = (enc.y ?? []).includes(c.name);
                return (
                  <Checkbox
                    key={c.name}
                    id={`y-${c.name}`}
                    label={c.name}
                    checked={on}
                    onChange={(e) => {
                      const single = w.type === "kpi" || w.type === "pie";
                      const next = e.target.checked ? (single ? [c.name] : [...(enc.y ?? []), c.name]) : (enc.y ?? []).filter((n) => n !== c.name);
                      setEnc({ y: next });
                    }}
                  />
                );
              })}
            </fieldset>
          ) : (
            <fieldset className="flex flex-col gap-1.5">
              <legend className="mb-1 text-body font-medium text-ink">Columns (none checked: all)</legend>
              {columns.map((c) => (
                <Checkbox
                  key={c.name}
                  id={`col-${c.name}`}
                  label={c.name}
                  checked={(enc.columns ?? []).includes(c.name)}
                  onChange={(e) => setEnc({ columns: e.target.checked ? [...(enc.columns ?? []), c.name] : (enc.columns ?? []).filter((n) => n !== c.name) })}
                />
              ))}
            </fieldset>
          )}
          {cartesian ? (
            <Field id="widget-color" label="Split by" optional hint="One series per value of this column (four at most; the rest is Other).">
              <Select id="widget-color" aria-label="Split by" value={enc.color ?? NONE} onValueChange={(v) => setEnc({ color: pick(v) })} options={[{ value: NONE, label: "None" }, ...columnOptions]} />
            </Field>
          ) : null}
          {w.type !== "table" ? (
            <Field id="widget-agg" label="Aggregation">
              <Select id="widget-agg" aria-label="Aggregation" value={enc.agg ?? "none"} onValueChange={(v) => setEnc({ agg: v as Agg })} options={AGGS} />
            </Field>
          ) : null}
          {w.type === "pie" ? <p className="text-xs text-muted">A pie shows at most four slices. Close values read better as a bar chart.</p> : null}
          {w.dataset ? (
            <SuggestChart
              dataset={w.dataset}
              columns={columns}
              onAccept={(s) => setW({ ...w, type: s.type, title: s.title || w.title, encodings: s.encodings })}
            />
          ) : null}
        </>
      )}
      <div className="flex justify-end gap-2 border-t border-border pt-3">
        <Button type="button" variant="ghost" onClick={onClose}>
          Cancel
        </Button>
        <Button type="submit" variant="primary">
          Apply
        </Button>
      </div>
    </form>
  );
}
