"use client";

import { Plus, Trash2 } from "lucide-react";
import { useState } from "react";
import { Button, ErrorBanner, Field, Input, Select, SlideOver, Textarea, useToast } from "@/components/kit";
import type { FeatureTable } from "@/lib/api/endpoints/ai";
import { useCreateFeatureTable } from "../queries";
import { SchemaPicker } from "../shared/schema-picker";
import { COLUMN_TYPES, initialFeatureForm, namedColumns, newColumn, toFeatureBody, validateFeature, type FeatureForm } from "./feature-form";

type Props = { open: boolean; onOpenChange: (open: boolean) => void; onCreated?: (table: FeatureTable) => void };

const NONE = "-";

/** Create a feature table: location, columns, primary keys, optional timestamp key (CREATE TABLE on the schema). */
export function CreateFeatureTable(props: Props) {
  return props.open ? <Panel {...props} /> : null;
}

function Panel({ open, onOpenChange, onCreated }: Props) {
  const [form, setForm] = useState<FeatureForm>(initialFeatureForm);
  const [touched, setTouched] = useState(false);
  const create = useCreateFeatureTable();
  const { toast } = useToast();
  const errors = touched ? validateFeature(form) : {};
  const names = namedColumns(form);
  const set = (patch: Partial<FeatureForm>) => setForm((f) => ({ ...f, ...patch }));
  const setColumn = (key: string, patch: { name?: string; type?: string }) =>
    setForm((f) => ({ ...f, columns: f.columns.map((c) => (c.key === key ? { ...c, ...patch } : c)) }));

  const submit = () => {
    setTouched(true);
    if (Object.keys(validateFeature(form)).length > 0) return;
    create.mutate(toFeatureBody(form), {
      onSuccess: (table) => {
        toast({ title: `Feature table ${table.full_name} created.` });
        onOpenChange(false);
        onCreated?.(table);
      },
    });
  };

  return (
    <SlideOver
      open={open}
      onOpenChange={onOpenChange}
      title="Create feature table"
      subtitle="A catalog table with a primary key, governed and audited like any table. You become its owner."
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
        <SchemaPicker id="ft-location" label="Location" value={{ catalog: form.catalog, schema: form.schema }} onChange={(next) => set(next)} error={errors.location} hint="Needs CREATE TABLE on the schema." />
        <Field id="ft-name" label="Table name" error={errors.name}>
          <Input id="ft-name" autoComplete="off" value={form.name} aria-invalid={errors.name ? true : undefined} onChange={(e) => set({ name: e.target.value })} />
        </Field>
        <fieldset className="flex flex-col gap-2">
          <legend className="mb-1 text-xs font-medium text-foreground">Columns</legend>
          {form.columns.map((column, i) => (
            <div key={column.key} className="flex items-center gap-2">
              <Input aria-label={`Column ${i + 1} name`} placeholder="name" value={column.name} onChange={(e) => setColumn(column.key, { name: e.target.value })} />
              <Select size="md" aria-label={`Column ${i + 1} type`} className="w-40 shrink-0" value={column.type} onValueChange={(type) => setColumn(column.key, { type })} options={COLUMN_TYPES.map((t) => ({ value: t, label: t }))} />
              <Button
                variant="ghost"
                size="sm"
                iconOnly
                icon={Trash2}
                aria-label={`Remove column ${i + 1}`}
                disabled={form.columns.length === 1}
                onClick={() => setForm((f) => ({ ...f, columns: f.columns.filter((c) => c.key !== column.key) }))}
              />
            </div>
          ))}
          <div>
            <Button size="sm" icon={Plus} onClick={() => setForm((f) => ({ ...f, columns: [...f.columns, newColumn()] }))}>
              Add column
            </Button>
          </div>
          {errors.columns ? (
            <p role="alert" className="text-xs text-destructive">
              {errors.columns}
            </p>
          ) : null}
        </fieldset>
        <fieldset className="flex flex-col gap-1">
          <legend className="mb-1 text-xs font-medium text-foreground">Primary keys</legend>
          <div className="flex flex-wrap gap-x-4 gap-y-1">
            {names.map((name) => (
              <label key={name} className="flex items-center gap-1.5 text-[13px] text-foreground">
                <input
                  type="checkbox"
                  className="accent-accent"
                  checked={form.primaryKeys.includes(name)}
                  onChange={(e) => set({ primaryKeys: e.target.checked ? [...form.primaryKeys, name] : form.primaryKeys.filter((k) => k !== name) })}
                />
                <span className="font-mono text-xs">{name}</span>
              </label>
            ))}
          </div>
          {errors.primaryKeys ? (
            <p role="alert" className="text-xs text-destructive">
              {errors.primaryKeys}
            </p>
          ) : (
            <p className="text-xs text-muted">Together they identify one row (an entity, e.g. a customer).</p>
          )}
        </fieldset>
        <Field id="ft-timestamp" label="Timestamp key (optional)" hint="For point-in-time lookups when building training sets." error={errors.timestampKey}>
          <Select
            id="ft-timestamp"
            aria-label="Timestamp key"
            value={form.timestampKey || NONE}
            onValueChange={(value) => set({ timestampKey: value === NONE ? "" : value })}
            options={[{ value: NONE, label: "None" }, ...names.map((n) => ({ value: n, label: n }))]}
          />
        </Field>
        <Field id="ft-comment" label="Comment (optional)">
          <Textarea id="ft-comment" rows={2} value={form.comment} onChange={(e) => set({ comment: e.target.value })} />
        </Field>
        {create.error ? <ErrorBanner error={create.error} /> : null}
        <button type="submit" hidden />
      </form>
    </SlideOver>
  );
}
