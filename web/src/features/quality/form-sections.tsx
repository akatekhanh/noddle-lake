"use client";

import { Plus, X } from "lucide-react";
import { Button, Checkbox, Field, Input, SegmentedControl, Select, type SelectOption } from "@/components/kit";
import {
  ALERT_METRICS,
  GRANULARITIES,
  MAX_ALERTS,
  MAX_CUSTOM_METRICS,
  MAX_SLICES,
  MODES,
  columnClass,
  type FormColumn,
  type FormErrors,
  type FormState,
} from "./form-model";

// The sections of the monitor setup form. Each takes the whole form state
// and a patch callback; checks live in form-model.ts.

type SectionProps = { form: FormState; set: (patch: Partial<FormState>) => void; columns: FormColumn[]; errors: FormErrors };

const NONE = "__none__";

function columnOptions(columns: FormColumn[], keep: (c: FormColumn) => boolean, none?: string): SelectOption[] {
  const options = columns.filter(keep).map((c) => ({ value: c.name, label: c.name, hint: c.type.toLowerCase() }));
  return none ? [{ value: NONE, label: none }, ...options] : options;
}

function ColumnSelect({ id, label, value, onChange, options, error, hint, optional }: { id: string; label: string; value: string; onChange: (v: string) => void; options: SelectOption[]; error?: string; hint?: string; optional?: boolean }) {
  return (
    <Field id={id} label={label} error={error} hint={hint} optional={optional} required={!optional}>
      <Select id={id} aria-label={label} value={value === "" ? NONE : value} onValueChange={(v) => onChange(v === NONE ? "" : v)} options={options} placeholder="Choose a column" />
    </Field>
  );
}

/** Mode, timestamp, granularities and the inference fields. */
export function ModeSection({ form, set, columns, errors }: SectionProps) {
  const temporal = columnOptions(columns, (c) => columnClass(c.type) === "temporal");
  const any = columnOptions(columns, () => true);
  const numeric = (none?: string) => columnOptions(columns, (c) => columnClass(c.type) === "numeric", none);
  const toggle = (g: (typeof GRANULARITIES)[number], on: boolean) =>
    set({ granularities: on ? GRANULARITIES.filter((x) => x === g || form.granularities.includes(x)) : form.granularities.filter((x) => x !== g) });
  return (
    <div className="flex flex-col gap-4">
      <Field id="quality-mode" label="Mode" hint={MODES.find((m) => m.value === form.mode)?.hint}>
        <SegmentedControl aria-label="Mode" value={form.mode} onChange={(mode) => set({ mode })} options={MODES.map((m) => ({ value: m.value, label: m.label }))} />
      </Field>
      {form.mode === "snapshot" ? null : (
        <>
          <ColumnSelect id="quality-timestamp" label="Timestamp column" value={form.timestampCol} onChange={(timestampCol) => set({ timestampCol })} options={temporal} error={errors.timestampCol} hint={temporal.length === 0 ? "The table has no date or timestamp column." : undefined} />
          <Field id="quality-granularities" label="Granularities" error={errors.granularities} required>
            <div id="quality-granularities" className="flex flex-wrap gap-4">
              {GRANULARITIES.map((g) => (
                <Checkbox key={g} label={g} checked={form.granularities.includes(g)} onChange={(e) => toggle(g, e.target.checked)} />
              ))}
            </div>
          </Field>
        </>
      )}
      {form.mode === "inference_log" ? (
        <div className="grid gap-3 sm:grid-cols-2">
          <ColumnSelect id="quality-model-id" label="Model id column" value={form.modelIdCol} onChange={(modelIdCol) => set({ modelIdCol })} options={any} error={errors.modelIdCol} />
          <ColumnSelect id="quality-prediction" label="Prediction column" value={form.predictionCol} onChange={(predictionCol) => set({ predictionCol })} options={any} error={errors.predictionCol} />
          <ColumnSelect id="quality-label" label="Label column" optional value={form.labelCol} onChange={(labelCol) => set({ labelCol })} options={columnOptions(columns, () => true, "No label")} hint="Model quality is computed from labelled rows." />
          <Field id="quality-problem" label="Problem type">
            <SegmentedControl
              aria-label="Problem type"
              value={form.problemType}
              onChange={(problemType) => set({ problemType })}
              options={[
                { value: "classification", label: "Classification" },
                { value: "regression", label: "Regression" },
              ]}
            />
          </Field>
          <ColumnSelect id="quality-latency" label="Latency column" optional value={form.latencyCol} onChange={(latencyCol) => set({ latencyCol })} options={numeric("No latency column")} />
          <Field id="quality-tokens" label="Token columns" optional>
            <div id="quality-tokens" className="flex flex-wrap gap-3">
              {numeric().map((o) => (
                <Checkbox
                  key={o.value}
                  label={o.label}
                  checked={form.tokenCols.includes(o.value)}
                  onChange={(e) => set({ tokenCols: e.target.checked ? [...form.tokenCols, o.value] : form.tokenCols.filter((c) => c !== o.value) })}
                />
              ))}
            </div>
          </Field>
        </div>
      ) : null}
    </div>
  );
}

/** Which columns to profile: all of a supported type, or a chosen few. */
export function ColumnsSection({ form, set, columns }: SectionProps) {
  const profilable = columns.filter((c) => columnClass(c.type) !== "other");
  const all = form.columns.length === 0;
  return (
    <Field id="quality-columns" label="Columns to profile" hint="Nested and binary columns are not profiled.">
      <div id="quality-columns" className="flex flex-col gap-2">
        <Checkbox label="Every column of a supported type" checked={all} onChange={(e) => set({ columns: e.target.checked ? [] : profilable.map((c) => c.name) })} />
        {all ? null : (
          <div className="flex flex-wrap gap-3 pl-5">
            {profilable.map((c) => (
              <Checkbox
                key={c.name}
                label={c.name}
                checked={form.columns.includes(c.name)}
                onChange={(e) => set({ columns: e.target.checked ? [...form.columns, c.name] : form.columns.filter((x) => x !== c.name) })}
              />
            ))}
          </div>
        )}
      </div>
    </Field>
  );
}

function RemoveButton({ label, onClick }: { label: string; onClick: () => void }) {
  return <Button variant="ghost" size="sm" iconOnly icon={X} aria-label={label} onClick={onClick} />;
}

/** Slicing expressions, one per row. */
export function SlicingSection({ form, set, errors }: SectionProps) {
  const rows = form.slicingExprs;
  const update = (i: number, v: string) => set({ slicingExprs: rows.map((r, j) => (j === i ? v : r)) });
  return (
    <Field id="quality-slicing" label="Slicing expressions" optional error={errors.slicing} hint="Row-level SQL over the table's columns, e.g. region or amount > 100. Each value becomes a slice besides the whole table.">
      <div id="quality-slicing" className="flex flex-col gap-2">
        {rows.map((r, i) => (
          <div key={i} className="flex items-center gap-2">
            <Input aria-label={`Slicing expression ${i + 1}`} value={r} onChange={(e) => update(i, e.target.value)} mono />
            <RemoveButton label={`Remove slicing expression ${i + 1}`} onClick={() => set({ slicingExprs: rows.filter((_, j) => j !== i) })} />
          </div>
        ))}
        <div>
          <Button size="sm" icon={Plus} disabled={rows.length >= MAX_SLICES} onClick={() => set({ slicingExprs: [...rows, ""] })}>
            Add expression
          </Button>
        </div>
      </div>
    </Field>
  );
}

/** Custom metrics: a name and an aggregate SQL expression each. */
export function CustomMetricsSection({ form, set, errors }: SectionProps) {
  const rows = form.customMetrics;
  const update = (i: number, patch: Partial<(typeof rows)[number]>) => set({ customMetrics: rows.map((r, j) => (j === i ? { ...r, ...patch } : r)) });
  return (
    <Field id="quality-custom" label="Custom metrics" optional error={errors.customMetrics} hint="An aggregate SQL expression over the table's columns, e.g. avg(amount) / nullif(max(amount), 0).">
      <div id="quality-custom" className="flex flex-col gap-2">
        {rows.map((r, i) => (
          <div key={i} className="flex items-center gap-2">
            <Input aria-label={`Custom metric ${i + 1} name`} placeholder="name" value={r.name} onChange={(e) => update(i, { name: e.target.value })} className="w-40 shrink-0" />
            <Input aria-label={`Custom metric ${i + 1} expression`} placeholder="aggregate expression" value={r.definition} onChange={(e) => update(i, { definition: e.target.value })} mono />
            <RemoveButton label={`Remove custom metric ${i + 1}`} onClick={() => set({ customMetrics: rows.filter((_, j) => j !== i) })} />
          </div>
        ))}
        <div>
          <Button size="sm" icon={Plus} disabled={rows.length >= MAX_CUSTOM_METRICS} onClick={() => set({ customMetrics: [...rows, { name: "", definition: "" }] })}>
            Add metric
          </Button>
        </div>
      </div>
    </Field>
  );
}

/** Alert thresholds the charts flag windows against. */
export function AlertsSection({ form, set, columns, errors }: SectionProps) {
  const rows = form.alerts;
  const update = (i: number, patch: Partial<(typeof rows)[number]>) => set({ alerts: rows.map((r, j) => (j === i ? { ...r, ...patch } : r)) });
  const metrics: SelectOption[] = [
    ...ALERT_METRICS.map((m) => ({ value: m, label: m })),
    ...form.customMetrics.filter((m) => m.name.trim() !== "").map((m) => ({ value: m.name.trim(), label: m.name.trim(), hint: "custom" })),
  ];
  const columnChoices = columnOptions(columns, (c) => columnClass(c.type) !== "other", "Every column");
  return (
    <Field id="quality-alerts" label="Alert thresholds" optional error={errors.alerts} hint="Windows past a threshold are flagged on the charts. Notifications are not sent yet.">
      <div id="quality-alerts" className="flex flex-col gap-2">
        {rows.map((r, i) => (
          <div key={i} className="flex flex-wrap items-center gap-2">
            <Select aria-label={`Alert ${i + 1} metric`} size="sm" value={r.metric || NONE} onValueChange={(v) => update(i, { metric: v === NONE ? "" : v })} options={[{ value: NONE, label: "Metric" }, ...metrics]} className="w-40" />
            <Select aria-label={`Alert ${i + 1} column`} size="sm" value={r.column || NONE} onValueChange={(v) => update(i, { column: v === NONE ? "" : v })} options={columnChoices} className="w-40" />
            <Select
              aria-label={`Alert ${i + 1} comparison`}
              size="sm"
              value={r.comparison}
              onValueChange={(v) => update(i, { comparison: v === "lt" ? "lt" : "gt" })}
              options={[
                { value: "gt", label: "above" },
                { value: "lt", label: "below" },
              ]}
              className="w-24"
            />
            <Input aria-label={`Alert ${i + 1} threshold`} inputMode="decimal" value={r.threshold} onChange={(e) => update(i, { threshold: e.target.value })} className="w-28" />
            <RemoveButton label={`Remove alert ${i + 1}`} onClick={() => set({ alerts: rows.filter((_, j) => j !== i) })} />
          </div>
        ))}
        <div>
          <Button size="sm" icon={Plus} disabled={rows.length >= MAX_ALERTS} onClick={() => set({ alerts: [...rows, { metric: "psi", column: "", comparison: "gt", threshold: "0.2" }] })}>
            Add alert
          </Button>
        </div>
      </div>
    </Field>
  );
}
