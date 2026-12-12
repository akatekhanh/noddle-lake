"use client";

import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Button, ErrorBanner, Field, Input, Select, SlideOver, useToast } from "@/components/kit";
import { catalogKeys } from "@/features/catalog/queries";
import { LakeTablePicker } from "@/features/oltp/shared/lake-table-picker";
import type { VectorIndex } from "@/lib/api/endpoints/ai";
import { getTable } from "@/lib/api/endpoints/catalog";
import { isApiError } from "@/lib/api/errors";
import { useCreateVectorIndex, useServingEndpoints, useVectorEndpoints } from "../queries";
import { endpointTasks, reaches } from "../serving/model";
import { SchemaPicker } from "../shared/schema-picker";
import { initialIndexForm, sourceName, toIndexBody, validateIndex, type EmbeddingSource, type IndexForm } from "./index-form";

type Props = { open: boolean; onOpenChange: (open: boolean) => void; endpoint?: string; onCreated: (index: VectorIndex) => void };

const REFUSAL_HINT: Record<string, string> = {
  PERMISSION_DENIED: "Creating an index needs CAN_USE on the endpoint, CREATE TABLE on the schema, SELECT on the source table and CAN_QUERY on the embedding endpoint.",
  INVALID_PARAMETER_VALUE: "A source table with a row filter or column mask cannot be indexed; index a table without them.",
};

const VECTOR_TYPES = /array|vector|float\[\]|double\[\]/i;

/** Create a vector index in a slide-over editor. */
export function CreateIndexPanel(props: Props) {
  return props.open ? <Panel key={props.endpoint ?? ""} {...props} /> : null;
}

function Panel({ open, onOpenChange, endpoint, onCreated }: Props) {
  const [form, setForm] = useState<IndexForm>(() => initialIndexForm(endpoint));
  const [touched, setTouched] = useState(false);
  const endpoints = useVectorEndpoints();
  const serving = useServingEndpoints();
  const create = useCreateVectorIndex();
  const { toast } = useToast();
  const source = sourceName(form);
  const table = useQuery({ queryKey: catalogKeys.table(source), queryFn: () => getTable(source), enabled: source !== "" });
  const columns = table.data?.columns ?? [];
  const errors = touched ? validateIndex(form) : {};
  const set = (patch: Partial<IndexForm>) => setForm((f) => ({ ...f, ...patch }));
  const embedders = (serving.data ?? []).filter((e) => reaches(e.caller_level, "CAN_QUERY") && endpointTasks(e).includes("embeddings"));
  const usable = (endpoints.data ?? []).filter((e) => e.caller_level === "CAN_USE" || e.caller_level === "CAN_MANAGE" || e.caller_level === undefined);
  const columnOptions = (filter: (type: string) => boolean = () => true) =>
    columns.filter((c) => filter(c.type_text ?? c.type_name ?? "")).map((c) => ({ value: c.name ?? "", label: `${c.name} (${c.type_text ?? c.type_name ?? "?"})` }));
  const columnPlaceholder = source === "" ? "Pick the source table first" : table.isLoading ? "Loading..." : "Pick a column";

  const submit = () => {
    setTouched(true);
    if (Object.keys(validateIndex(form)).length > 0) return;
    create.mutate(toIndexBody(form), {
      onSuccess: (index) => {
        toast({ title: `Index ${index.name} created; its first sync is queued.` });
        onOpenChange(false);
        onCreated(index);
      },
    });
  };

  return (
    <SlideOver
      open={open}
      onOpenChange={onOpenChange}
      title="Create vector index"
      subtitle="A catalog object in a schema, kept in sync with its source table's snapshots."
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
        <Field id="index-endpoint" label="Vector search endpoint" hint="Needs CAN_USE on it." error={errors.endpoint}>
          <Select
            id="index-endpoint"
            aria-label="Vector search endpoint"
            value={form.endpoint}
            onValueChange={(value) => set({ endpoint: value })}
            placeholder={endpoints.isPending ? "Loading..." : "Pick an endpoint"}
            options={usable.map((e) => ({ value: e.name, label: e.name }))}
          />
        </Field>
        <SchemaPicker
          id="index-location"
          label="Index location"
          value={{ catalog: form.catalog, schema: form.schema }}
          onChange={(next) => set(next)}
          error={errors.location}
          hint="Needs CREATE TABLE on the schema; the index is governed like a table."
        />
        <Field id="index-name" label="Index name" error={errors.name} hint={form.catalog && form.schema ? `${form.catalog}.${form.schema}.${form.name || "<name>"}` : undefined}>
          <Input id="index-name" autoComplete="off" value={form.name} aria-invalid={errors.name ? true : undefined} onChange={(e) => set({ name: e.target.value })} />
        </Field>
        <LakeTablePicker
          id="index-source"
          label="Source table"
          value={form.source}
          onChange={(next) => set({ source: next, primaryKey: "", textColumn: "", vectorColumn: "" })}
          error={errors.source}
          hint="Needs SELECT on it. A table with a row filter or column mask is refused."
        />
        <Field id="index-pk" label="Primary key" error={errors.primaryKey}>
          <Select id="index-pk" aria-label="Primary key" value={form.primaryKey} disabled={columns.length === 0} onValueChange={(primaryKey) => set({ primaryKey })} placeholder={columnPlaceholder} options={columnOptions()} />
        </Field>
        <Field id="index-embedding" label="Embeddings">
          <Select
            id="index-embedding"
            aria-label="Embedding source"
            value={form.embedding}
            onValueChange={(value) => set({ embedding: value as EmbeddingSource })}
            options={[
              { value: "text", label: "Compute from a text column" },
              { value: "vector", label: "Use a vector column" },
            ]}
          />
        </Field>
        {form.embedding === "text" ? (
          <div className="grid gap-3 sm:grid-cols-2">
            <Field id="index-text-column" label="Text column" error={errors.textColumn}>
              <Select id="index-text-column" aria-label="Text column" value={form.textColumn} disabled={columns.length === 0} onValueChange={(textColumn) => set({ textColumn })} placeholder={columnPlaceholder} options={columnOptions((t) => /string|text|varchar|char/i.test(t) || t === "")} />
            </Field>
            <Field id="index-embedding-endpoint" label="Embedding endpoint" hint="A serving endpoint with an embeddings task that you hold CAN_QUERY on." error={errors.embeddingEndpoint}>
              <Select
                id="index-embedding-endpoint"
                aria-label="Embedding endpoint"
                value={form.embeddingEndpoint}
                onValueChange={(embeddingEndpoint) => set({ embeddingEndpoint })}
                placeholder={serving.isPending ? "Loading..." : embedders.length === 0 ? "No embedding endpoints" : "Pick an endpoint"}
                options={embedders.map((e) => ({ value: e.name, label: e.name }))}
              />
            </Field>
          </div>
        ) : (
          <div className="grid gap-3 sm:grid-cols-2">
            <Field id="index-vector-column" label="Vector column" error={errors.vectorColumn}>
              <Select id="index-vector-column" aria-label="Vector column" value={form.vectorColumn} disabled={columns.length === 0} onValueChange={(vectorColumn) => set({ vectorColumn })} placeholder={columnPlaceholder} options={columnOptions((t) => VECTOR_TYPES.test(t) || t === "")} />
            </Field>
            <Field id="index-dimension" label="Dimension" error={errors.dimension}>
              <Input id="index-dimension" inputMode="numeric" value={form.dimension} aria-invalid={errors.dimension ? true : undefined} onChange={(e) => set({ dimension: e.target.value })} />
            </Field>
          </div>
        )}
        <Field id="index-sync" label="Sync" hint="Triggered syncs on Sync now; continuous follows every new snapshot of the source.">
          <Select
            id="index-sync"
            aria-label="Sync mode"
            value={form.sync}
            onValueChange={(sync) => set({ sync: sync as IndexForm["sync"] })}
            options={[
              { value: "triggered", label: "Triggered" },
              { value: "continuous", label: "Continuous" },
            ]}
          />
        </Field>
        {create.error ? (
          <div className="flex flex-col gap-1">
            <ErrorBanner error={create.error} />
            {isApiError(create.error) && REFUSAL_HINT[create.error.code] ? <p className="text-xs text-muted">{REFUSAL_HINT[create.error.code]}</p> : null}
          </div>
        ) : null}
        <button type="submit" hidden />
      </form>
    </SlideOver>
  );
}
