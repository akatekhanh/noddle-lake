"use client";

import { Play, Plus, Trash2 } from "lucide-react";
import { useState } from "react";
import { Button, EmptyState, Field, Input, Select, Textarea } from "@/components/kit";
import { GatedButton } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { QueryResult } from "@/lib/gateway/run-query";
import { ResultTable } from "../charts/widget-view";
import type { Dataset, DatasetParameter, Definition, ParameterType } from "../api";
import { IDENTIFIER, toIdentifier } from "../model";
import { datasetErrorCue, runStatement } from "../run-dataset";
import { datasetRequest } from "../statement";
import type { Suggestion } from "../suggest";
import { newDataset, removeDataset, setDataset } from "./draft";
import { SuggestChart } from "./suggest-chart";

// Datasets of the draft: a name (an identifier widgets and filters refer
// to), one read-only SQL statement, typed parameters it names as :name.
// Run previews the statement on the dashboard's warehouse as the editor.

const TYPES: ParameterType[] = ["string", "long", "double", "boolean", "date", "timestamp"];

type Preview = { result?: QueryResult; error?: unknown; running: boolean };

type Props = { def: Definition; onChange: (def: Definition) => void; onSuggest: (dataset: string, s: Suggestion) => void };

export function DatasetsPanel({ def, onChange, onSuggest }: Props) {
  const { workspace } = useWorkspaceRoute();
  const [selected, setSelected] = useState(0);
  const [previews, setPreviews] = useState<Record<number, Preview>>({});
  const ds = def.datasets[selected] ?? def.datasets[0];
  const index = ds ? def.datasets.indexOf(ds) : -1;
  const preview = previews[index];
  const update = (next: Dataset) => ds && onChange(setDataset(def, ds.name, next));
  const setParam = (i: number, patch: Partial<DatasetParameter>) =>
    ds && update({ ...ds, parameters: (ds.parameters ?? []).map((p, j) => (j === i ? { ...p, ...patch } : p)) });

  const run = async () => {
    if (!ds || !def.warehouse_id) return;
    setPreviews((all) => ({ ...all, [index]: { running: true } }));
    try {
      const result = await runStatement(workspace.name, def.warehouse_id, datasetRequest(def, ds, {}));
      setPreviews((all) => ({ ...all, [index]: { running: false, result } }));
    } catch (error) {
      setPreviews((all) => ({ ...all, [index]: { running: false, error } }));
    }
  };
  const add = () => {
    const next = newDataset(def);
    onChange({ ...def, datasets: [...def.datasets, next] });
    setSelected(def.datasets.length);
  };

  return (
    <div className="grid gap-4 md:grid-cols-[14rem_1fr]">
      <nav aria-label="Datasets" className="flex flex-col gap-1">
        {def.datasets.map((d, i) => (
          <button
            key={i}
            type="button"
            aria-current={i === index ? "true" : undefined}
            onClick={() => setSelected(i)}
            className="truncate rounded-md px-2.5 py-1.5 text-left text-body text-foreground hover:bg-subtle aria-[current=true]:bg-accent-soft aria-[current=true]:font-medium aria-[current=true]:text-ink"
          >
            {d.title || d.name}
          </button>
        ))}
        <Button size="sm" icon={Plus} onClick={add} className="mt-1 self-start">
          Add dataset
        </Button>
      </nav>
      {!ds ? (
        <EmptyState kind="no-data" bordered description="A dataset is one SQL query; widgets chart its rows. Add one to start." />
      ) : (
        <section aria-label={`Dataset ${ds.name}`} className="flex min-w-0 flex-col gap-3">
          <div className="grid gap-3 sm:grid-cols-2">
            <Field id="ds-name" label="Name" error={IDENTIFIER.test(ds.name) ? null : "Letters, digits and underscores; not starting with a digit."}>
              <Input id="ds-name" mono value={ds.name} onChange={(e) => update({ ...ds, name: e.target.value })} onBlur={() => !IDENTIFIER.test(ds.name) && update({ ...ds, name: toIdentifier(ds.name) })} />
            </Field>
            <Field id="ds-title" label="Title" optional>
              <Input id="ds-title" value={ds.title ?? ""} onChange={(e) => update({ ...ds, title: e.target.value || null })} />
            </Field>
            <Field id="ds-catalog" label="Default catalog" optional>
              <Input id="ds-catalog" mono value={ds.catalog ?? ""} onChange={(e) => update({ ...ds, catalog: e.target.value || null })} />
            </Field>
            <Field id="ds-schema" label="Default schema" optional>
              <Input id="ds-schema" mono value={ds.schema ?? ""} onChange={(e) => update({ ...ds, schema: e.target.value || null })} />
            </Field>
          </div>
          <Field id="ds-sql" label="SQL" hint="One read-only statement. Name parameters as :name; their values are bound, never pasted into the text.">
            <Textarea id="ds-sql" mono rows={8} value={ds.sql} onChange={(e) => update({ ...ds, sql: e.target.value })} />
          </Field>
          <fieldset className="flex flex-col gap-2">
            <legend className="mb-1 text-body font-medium text-ink">Parameters</legend>
            {(ds.parameters ?? []).map((p, i) => (
              <div key={i} className="flex flex-wrap items-center gap-2">
                <Input aria-label={`Name of parameter ${i + 1}`} mono compact className="w-36" value={p.name} onChange={(e) => setParam(i, { name: e.target.value })} />
                <Select aria-label={`Type of parameter ${i + 1}`} size="sm" className="w-32" value={p.type} onValueChange={(v) => setParam(i, { type: v as ParameterType })} options={TYPES.map((t) => ({ value: t, label: t }))} />
                <Input aria-label={`Default of parameter ${i + 1}`} compact className="w-40" placeholder="Default" value={p.default ?? ""} onChange={(e) => setParam(i, { default: e.target.value || null })} />
                <Button size="xs" variant="ghost" iconOnly icon={Trash2} aria-label={`Remove parameter ${p.name || i + 1}`} onClick={() => update({ ...ds, parameters: (ds.parameters ?? []).filter((_, j) => j !== i) })} />
              </div>
            ))}
            <div>
              <Button size="sm" icon={Plus} onClick={() => update({ ...ds, parameters: [...(ds.parameters ?? []), { name: `p${(ds.parameters ?? []).length + 1}`, type: "string", default: null }] })}>
                Add parameter
              </Button>
            </div>
          </fieldset>
          <div className="flex flex-wrap items-center gap-2">
            <GatedButton allowed={Boolean(def.warehouse_id)} reason="Pick a SQL warehouse in Settings first." size="sm" icon={Play} loading={preview?.running} onClick={() => void run()}>
              Run
            </GatedButton>
            <Button
              size="sm"
              variant="ghost"
              icon={Trash2}
              onClick={() => {
                onChange(removeDataset(def, ds.name));
                setSelected(0);
              }}
            >
              Remove dataset
            </Button>
          </div>
          {preview?.error ? (
            <EmptyState kind="error" compact title={datasetErrorCue(preview.error).title} description={datasetErrorCue(preview.error).detail} />
          ) : null}
          {preview?.result ? (
            <>
              <p className="text-xs text-muted">
                {preview.result.row_count.toLocaleString("en-US")} rows - columns {preview.result.columns.map((c) => `${c.name} (${c.type})`).join(", ")}
              </p>
              <SuggestChart dataset={ds.name} columns={preview.result.columns} onAccept={(s) => onSuggest(ds.name, s)} />
              <div className="max-h-80 overflow-auto rounded-md border border-border">
                <ResultTable result={preview.result} label={`Preview of ${ds.name}`} />
              </div>
            </>
          ) : null}
        </section>
      )}
    </div>
  );
}
