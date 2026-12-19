"use client";

import { Gauge } from "lucide-react";
import { useRouter } from "next/navigation";
import { useId, useMemo, useRef, useState } from "react";
import { Button, ErrorBanner, Field, Input, SlideOver, useToast } from "@/components/kit";
import { GatedButton, ObjectIcon } from "@/components/patterns";
import type { Access } from "@/features/permissions/use-access";
import { useAccess } from "@/features/permissions/use-access";
import { isApiError } from "@/lib/api/errors";
import { METRIC_VIEW_TYPE } from "@/lib/api/endpoints/metric-views";
import type { TableInfo } from "@/lib/api/types";
import { NAME_PATTERN } from "../objects/format";
import { useSchema } from "../queries";
import { useCatalogHref } from "../use-catalog-href";
import { draftDefinition, draftName } from "./draft";
import { useCreateMetricView } from "./queries";
import { editorProblems, useDefinitionCheck, ValidationSummary } from "./validation";
import { YamlEditor, type YamlEditorHandle } from "./yaml/yaml-editor";

// "Create metric view" on a table page: a slide-over with a YAML draft from
// the table's columns (draft.ts), checked as you type, created with
// createMetricView in the chosen schema, then opened. Gated on SELECT on the
// table and CREATE TABLE on its schema, each shown as the reason when missing
// (architecture.yaml#web_app.access_cues); the server checks every source.

/** Why the caller may not create one from this table, or "" when they may. */
export function createReason(table: Access, schema: Access, opts: { system: boolean; tableType: string }): string {
  if (opts.system) return "System tables are not metric view sources here; create one over a table in a managed catalog.";
  if (opts.tableType === METRIC_VIEW_TYPE) return "A metric view is never the source of another.";
  const lower = (text: string | null) => (text ?? "").replace(/^Needs/, "needs");
  if (!table.can.select) return `Creating a metric view from it ${lower(table.missing("SELECT"))}${table.known ? ` ${table.ask}` : ""}`.trim();
  if (!schema.holds("CREATE TABLE")) return `Creating a metric view here ${lower(schema.missing("CREATE TABLE"))}${schema.known ? ` ${schema.ask}` : ""}`.trim();
  return "";
}

type PanelProps = { table: TableInfo; fullName: string; open: boolean; onOpenChange: (open: boolean) => void };

function CreatePanel({ table, fullName, open, onOpenChange }: PanelProps) {
  const [name, setName] = useState(() => draftName(table.name));
  const [catalog, setCatalog] = useState(table.catalog_name);
  const [schema, setSchema] = useState(table.schema_name);
  const [comment, setComment] = useState("");
  const initial = useMemo(() => draftDefinition({ source: fullName, columns: table.columns ?? [] }), [fullName, table.columns]);
  const [definition, setDefinition] = useState(initial);
  const [touched, setTouched] = useState(false);
  const editor = useRef<YamlEditorHandle>(null);
  const summaryId = useId();
  const router = useRouter();
  const catalogHref = useCatalogHref();
  const { toast } = useToast();
  const create = useCreateMetricView();
  const check = useDefinitionCheck(definition, open);
  const markers = useMemo(() => editorProblems(check.problems), [check.problems]);

  const nameError = touched && !NAME_PATTERN.test(name.trim()) ? "Enter a name: letters, digits and underscores." : null;
  const exists = isApiError(create.error) && create.error.code === "ALREADY_EXISTS" ? `${catalog}.${schema}.${name.trim()} already exists. Pick another name.` : null;
  const refused = isApiError(create.error) && create.error.code === "PERMISSION_DENIED";
  const invalid = check.validation !== undefined && !check.validation.valid;
  const ready = catalog.trim() !== "" && schema.trim() !== "" && definition.trim() !== "" && !invalid && !check.checking;

  const submit = () => {
    setTouched(true);
    if (!NAME_PATTERN.test(name.trim()) || !ready) return;
    create.mutate(
      { catalog_name: catalog.trim(), schema_name: schema.trim(), name: name.trim(), definition, ...(comment.trim() ? { comment: comment.trim() } : {}) },
      {
        onSuccess: (view) => {
          toast({ title: `Metric view ${view.full_name} created.` });
          onOpenChange(false);
          router.push(catalogHref(view.catalog_name, view.schema_name, view.name));
        },
      },
    );
  };

  return (
    <SlideOver
      open={open}
      onOpenChange={onOpenChange}
      title="Create metric view"
      subtitle={`Dimensions and measures over ${fullName}. You become its owner.`}
      icon={<ObjectIcon kind="metric_view" size="md" />}
      width="lg"
      expandable
      dirty={definition !== initial || comment !== ""}
      footer={
        <div className="flex justify-end gap-2">
          <Button onClick={() => onOpenChange(false)}>Cancel</Button>
          <Button variant="primary" loading={create.isPending} disabled={!ready} onClick={submit}>
            Create
          </Button>
        </div>
      }
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        <Field id="metric-view-name" label="Name" required error={nameError ?? exists}>
          <Input id="metric-view-name" value={name} onChange={(event) => setName(event.target.value)} aria-invalid={nameError || exists ? true : undefined} />
        </Field>
        <div className="grid gap-3 sm:grid-cols-2">
          <Field id="metric-view-catalog" label="Catalog" required>
            <Input id="metric-view-catalog" value={catalog} onChange={(event) => setCatalog(event.target.value)} />
          </Field>
          <Field id="metric-view-schema" label="Schema" required hint="Needs CREATE TABLE on it.">
            <Input id="metric-view-schema" value={schema} onChange={(event) => setSchema(event.target.value)} />
          </Field>
        </div>
        <Field id="metric-view-comment" label="Comment" optional>
          <Input id="metric-view-comment" value={comment} onChange={(event) => setComment(event.target.value)} />
        </Field>
        <div className="flex flex-col gap-2">
          <span className="text-xs font-medium text-foreground">Definition</span>
          <p className="text-xs text-muted">Drafted from the columns: numbers as sum and average measures, the rest as dimensions, plus a row count. Edit before creating.</p>
          <YamlEditor
            value={definition}
            onChange={(text) => {
              setDefinition(text);
              if (create.error) create.reset();
            }}
            label="Metric view definition"
            problems={markers}
            describedBy={summaryId}
            editorRef={editor}
          />
          <ValidationSummary id={summaryId} check={check} empty={definition.trim() === ""} onReveal={(line) => editor.current?.revealLine(line)} />
        </div>
        {refused ? (
          <div role="alert" className="rounded-md border border-border bg-subtle px-3 py-2 text-xs leading-5">
            <p className="font-semibold text-ink">You can&apos;t create this metric view</p>
            <p className="text-foreground">
              It needs CREATE TABLE on schema {catalog}.{schema} (with USE CATALOG and USE SCHEMA) and SELECT on every table the definition reads. Ask the schema owner or a catalog admin.
            </p>
          </div>
        ) : create.error && !exists ? (
          <ErrorBanner error={create.error} onDismiss={() => create.reset()} />
        ) : null}
        <button type="submit" hidden />
      </form>
    </SlideOver>
  );
}

type ActionProps = { table: TableInfo; fullName: string; access: Access; system: boolean };

/** "Create metric view" on a table page, disabled with the reason when the caller may not. */
export function CreateMetricViewAction({ table, fullName, access, system }: ActionProps) {
  const schemaName = `${table.catalog_name}.${table.schema_name}`;
  const schemaOwner = useSchema(table.catalog_name, table.schema_name).data?.owner;
  const schemaAccess = useAccess("schema", schemaName, { owner: schemaOwner });
  const [open, setOpen] = useState(false);
  const [session, setSession] = useState(0);
  const checking = !system && (access.loading || schemaAccess.loading);
  const reason = checking ? "Checking your access..." : createReason(access, schemaAccess, { system, tableType: table.table_type });
  return (
    <>
      <GatedButton
        allowed={reason === ""}
        reason={reason}
        icon={Gauge}
        onClick={() => {
          setSession((n) => n + 1);
          setOpen(true);
        }}
      >
        Create metric view
      </GatedButton>
      {reason === "" && session > 0 ? <CreatePanel key={session} table={table} fullName={fullName} open={open} onOpenChange={setOpen} /> : null}
    </>
  );
}
