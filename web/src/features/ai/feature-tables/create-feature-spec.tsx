"use client";

import { Plus, Trash2 } from "lucide-react";
import { useState } from "react";
import { Button, Chip, ErrorBanner, Field, Input, Select, SlideOver, Textarea, useToast } from "@/components/kit";
import { useFeatureTables } from "../queries";
import { SchemaPicker } from "../shared/schema-picker";
import type { FeatureSpec } from "./api";
import {
  hasSpecErrors,
  initialSpecForm,
  newFunction,
  newLookup,
  specOutputs,
  toSpecBody,
  validateSpec,
  type FunctionDraft,
  type FunctionErrors,
  type LookupDraft,
  type LookupErrors,
  type SpecForm,
} from "./feature-spec-form";
import { useCreateFeatureSpec } from "./queries";

type Props = { open: boolean; onOpenChange: (open: boolean) => void; onCreated?: (spec: FeatureSpec) => void };

/**
 * Create a feature spec: lookups into feature tables and on-demand SQL
 * functions (CREATE FUNCTION on the schema, SELECT on each table, EXECUTE
 * on each function - all checked as you, the owner).
 */
export function CreateFeatureSpec(props: Props) {
  return props.open ? <Panel {...props} /> : null;
}

function Panel({ open, onOpenChange, onCreated }: Props) {
  const [form, setForm] = useState<SpecForm>(initialSpecForm);
  const [touched, setTouched] = useState(false);
  const create = useCreateFeatureSpec();
  const { toast } = useToast();
  const errors = touched ? validateSpec(form) : { lookups: {}, functions: {} };
  const set = (patch: Partial<SpecForm>) => setForm((f) => ({ ...f, ...patch }));
  const setLookup = (key: string, patch: Partial<LookupDraft>) => setForm((f) => ({ ...f, lookups: f.lookups.map((l) => (l.key === key ? { ...l, ...patch } : l)) }));
  const setFunction = (key: string, patch: Partial<FunctionDraft>) => setForm((f) => ({ ...f, functions: f.functions.map((x) => (x.key === key ? { ...x, ...patch } : x)) }));
  const outputs = specOutputs(form);

  const submit = () => {
    setTouched(true);
    if (hasSpecErrors(validateSpec(form))) return;
    create.mutate(toSpecBody(form), {
      onSuccess: (spec) => {
        toast({ title: `Feature spec ${spec.full_name} created.` });
        onOpenChange(false);
        onCreated?.(spec);
      },
    });
  };

  return (
    <SlideOver
      open={open}
      onOpenChange={onOpenChange}
      title="Create feature spec"
      subtitle="Lookups into feature tables and on-demand functions, served by a feature serving endpoint. It is a function of its schema; you become its owner."
      dirty
      footer={
        <>
          <Button onClick={() => onOpenChange(false)}>Cancel</Button>
          <Button variant="primary" loading={create.isPending} onClick={submit}>
            Create
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        <SchemaPicker id="fs-location" label="Location" value={{ catalog: form.catalog, schema: form.schema }} onChange={(next) => set(next)} error={errors.location} hint="Needs CREATE FUNCTION on the schema." />
        <Field id="fs-name" label="Spec name" error={errors.name}>
          <Input id="fs-name" autoComplete="off" value={form.name} aria-invalid={errors.name ? true : undefined} onChange={(e) => set({ name: e.target.value })} />
        </Field>
        <fieldset className="flex flex-col gap-2">
          <legend className="mb-1 text-xs font-medium text-foreground">Lookups</legend>
          {form.lookups.map((l, i) => (
            <LookupFields
              key={l.key}
              index={i}
              lookup={l}
              errors={errors.lookups[l.key] ?? {}}
              onChange={(patch) => setLookup(l.key, patch)}
              onRemove={() => setForm((f) => ({ ...f, lookups: f.lookups.filter((x) => x.key !== l.key) }))}
            />
          ))}
          <div>
            <Button size="sm" icon={Plus} onClick={() => setForm((f) => ({ ...f, lookups: [...f.lookups, newLookup()] }))}>
              Add lookup
            </Button>
          </div>
        </fieldset>
        <fieldset className="flex flex-col gap-2">
          <legend className="mb-1 text-xs font-medium text-foreground">On-demand functions</legend>
          {form.functions.map((f, i) => (
            <FunctionFields
              key={f.key}
              index={i}
              fn={f}
              errors={errors.functions[f.key] ?? {}}
              onChange={(patch) => setFunction(f.key, patch)}
              onRemove={() => setForm((x) => ({ ...x, functions: x.functions.filter((y) => y.key !== f.key) }))}
            />
          ))}
          <div>
            <Button size="sm" icon={Plus} onClick={() => setForm((f) => ({ ...f, functions: [...f.functions, newFunction()] }))}>
              Add function
            </Button>
          </div>
        </fieldset>
        <div className="flex flex-col gap-1">
          <span className="text-xs font-medium text-foreground">Outputs</span>
          <div className="flex flex-wrap gap-1" aria-label="Outputs">
            {outputs.length === 0 ? <span className="text-xs text-muted">None yet.</span> : outputs.map((o, i) => <Chip key={`${o}-${i}`} tone="outline" mono>{o}</Chip>)}
          </div>
          {errors.general ? (
            <p role="alert" className="text-xs text-destructive">
              {errors.general}
            </p>
          ) : null}
        </div>
        <Field id="fs-comment" label="Comment (optional)">
          <Textarea id="fs-comment" rows={2} value={form.comment} onChange={(e) => set({ comment: e.target.value })} />
        </Field>
        {create.error ? <ErrorBanner error={create.error} /> : null}
        <button type="submit" hidden />
      </form>
    </SlideOver>
  );
}

type LookupProps = { index: number; lookup: LookupDraft; errors: LookupErrors; onChange: (patch: Partial<LookupDraft>) => void; onRemove: () => void };

function LookupFields({ index, lookup, errors, onChange, onRemove }: LookupProps) {
  const tables = useFeatureTables();
  const label = `Lookup ${index + 1}`;
  const id = `fs-${lookup.key}`;
  const keys = tables.data?.find((t) => t.full_name === lookup.table)?.primary_keys ?? [];
  return (
    <div role="group" aria-label={label} className="flex flex-col gap-2 rounded-md border border-border p-3">
      <div className="flex items-center justify-between">
        <span className="text-xs font-semibold text-ink">{label}</span>
        <Button size="sm" variant="ghost" iconOnly icon={Trash2} aria-label={`Remove ${label.toLowerCase()}`} onClick={onRemove} />
      </div>
      <Field id={`${id}-table`} label="Feature table" hint="SELECT on it is checked as you." error={errors.table}>
        <Select
          id={`${id}-table`}
          aria-label={`${label} table`}
          value={lookup.table}
          onValueChange={(table) => onChange({ table })}
          placeholder={tables.isPending ? "Loading..." : tables.data?.length === 0 ? "No feature tables" : "Pick a feature table"}
          options={(tables.data ?? []).map((t) => ({ value: t.full_name, label: t.full_name, hint: t.primary_keys.join(", ") }))}
        />
      </Field>
      <Field id={`${id}-keys`} label="Lookup key" hint={keys.length ? `Request fields for ${keys.join(", ")}, in that order.` : "Request fields matched to the primary keys, in order."} error={errors.lookupKey}>
        <Input id={`${id}-keys`} aria-label={`${label} lookup key`} autoComplete="off" placeholder="customer_id" value={lookup.lookupKey} onChange={(e) => onChange({ lookupKey: e.target.value })} />
      </Field>
      <Field id={`${id}-features`} label="Features" hint="Columns to return, comma-separated." error={errors.features}>
        <Input id={`${id}-features`} aria-label={`${label} features`} autoComplete="off" placeholder="spend, visits" value={lookup.features} onChange={(e) => onChange({ features: e.target.value })} />
      </Field>
      <Field id={`${id}-rename`} label="Rename (optional)" hint="column=output, comma-separated." error={errors.rename}>
        <Input id={`${id}-rename`} aria-label={`${label} rename`} autoComplete="off" placeholder="spend=spend_30d" value={lookup.rename} onChange={(e) => onChange({ rename: e.target.value })} />
      </Field>
    </div>
  );
}

type FunctionProps = { index: number; fn: FunctionDraft; errors: FunctionErrors; onChange: (patch: Partial<FunctionDraft>) => void; onRemove: () => void };

function FunctionFields({ index, fn, errors, onChange, onRemove }: FunctionProps) {
  const label = `Function ${index + 1}`;
  const id = `fs-${fn.key}`;
  return (
    <div role="group" aria-label={label} className="flex flex-col gap-2 rounded-md border border-border p-3">
      <div className="flex items-center justify-between">
        <span className="text-xs font-semibold text-ink">{label}</span>
        <Button size="sm" variant="ghost" iconOnly icon={Trash2} aria-label={`Remove ${label.toLowerCase()}`} onClick={onRemove} />
      </div>
      <Field id={`${id}-fn`} label="SQL function" hint="catalog.schema.function, a SQL body over its parameters only. EXECUTE on it is checked as you." error={errors.fn}>
        <Input id={`${id}-fn`} aria-label={`${label} name`} autoComplete="off" placeholder="main.features.spend_per_visit" value={fn.fn} onChange={(e) => onChange({ fn: e.target.value })} />
      </Field>
      <Field id={`${id}-bindings`} label="Bindings" hint="parameter=field, where field is a request field or an earlier output." error={errors.bindings}>
        <Input id={`${id}-bindings`} aria-label={`${label} bindings`} autoComplete="off" placeholder="a=spend_30d, b=visits" value={fn.bindings} onChange={(e) => onChange({ bindings: e.target.value })} />
      </Field>
      <Field id={`${id}-output`} label="Output name" error={errors.output}>
        <Input id={`${id}-output`} aria-label={`${label} output`} autoComplete="off" value={fn.output} onChange={(e) => onChange({ output: e.target.value })} />
      </Field>
    </div>
  );
}
