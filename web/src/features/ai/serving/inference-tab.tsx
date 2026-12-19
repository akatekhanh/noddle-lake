"use client";

import { Database, History } from "lucide-react";
import Link from "next/link";
import { useState } from "react";
import { Button, Card, Checkbox, ErrorBanner, Field, Input, KeyValueList, useToast } from "@/components/kit";
import { GatedButton, ObjectIcon } from "@/components/patterns";
import { useCatalogHref } from "@/features/catalog/use-catalog-href";
import type { ServingEndpoint } from "@/lib/api/endpoints/ai";
import { isApiError } from "@/lib/api/errors";
import { useUpdateServingConfig } from "../queries";
import { SchemaPicker } from "../shared/schema-picker";
import { inferenceDraft, inferenceTableNames, PREFIX_RULE, splitTableName, validateInference, withInference, type InferenceDraft } from "./inference-form";
import { MANAGE_REASON } from "./model";
import { ReadOnlyNote } from "./read-only-note";

/** A full table name as a link to its Catalog page, with the table icon. */
export function TableLink({ fullName }: { fullName: string }) {
  const catalogHref = useCatalogHref();
  const parts = splitTableName(fullName);
  const body = (
    <>
      <ObjectIcon kind="table" />
      <span className="font-mono text-xs break-all">{fullName}</span>
    </>
  );
  if (!parts) return <span className="inline-flex items-center gap-1.5 text-foreground">{body}</span>;
  return (
    <Link href={catalogHref(...parts)} className="inline-flex items-center gap-1.5 text-ink hover:text-accent hover:underline">
      {body}
    </Link>
  );
}

function refusalHint(error: unknown, draft: InferenceDraft): string | null {
  if (!isApiError(error)) return null;
  if (error.code === "PERMISSION_DENIED") return `Enabling needs CREATE TABLE on ${draft.catalog}.${draft.schema} (with USE CATALOG and USE SCHEMA), checked as you.`;
  if (error.code === "ALREADY_EXISTS") return "A table this endpoint did not create already has one of these names. Pick another prefix or schema.";
  return null;
}

/**
 * The endpoint's inference tables (phase 13): <prefix>_payload, one row per
 * request, and <prefix>_traces, OpenTelemetry spans, written by the AI
 * gateway in the data plane. Read-only below CAN_MANAGE; saving sends the
 * whole config.
 */
export function InferenceTab({ endpoint, canManage }: { endpoint: ServingEndpoint; canManage: boolean }) {
  return <InferenceForm key={JSON.stringify(endpoint.config.inference_table ?? null)} endpoint={endpoint} canManage={canManage} />;
}

function InferenceForm({ endpoint, canManage }: { endpoint: ServingEndpoint; canManage: boolean }) {
  const [draft, setDraft] = useState<InferenceDraft>(() => inferenceDraft(endpoint.config, endpoint.name));
  const [touched, setTouched] = useState(false);
  const update = useUpdateServingConfig(endpoint.name);
  const { toast } = useToast();
  const errors = validateInference(draft);
  const shown = touched ? errors : {};
  const readOnly = !canManage;
  const preview = inferenceTableNames(draft);
  const created = endpoint.inference_tables;
  const createdNames = [created?.payload_table, created?.traces_table].filter((n): n is string => Boolean(n));
  const hint = refusalHint(update.error, draft);

  const save = () => {
    setTouched(true);
    if (Object.keys(errors).length > 0) return;
    update.mutate(withInference(endpoint.config, draft), {
      onSuccess: () => toast({ title: draft.enabled ? `Inference table of ${endpoint.name} enabled.` : `Inference table of ${endpoint.name} turned off.` }),
    });
  };

  return (
    <div className="flex flex-col gap-4">
      <form
        className="flex flex-col gap-4"
        aria-label="Inference table"
        onSubmit={(event) => {
          event.preventDefault();
          save();
        }}
      >
        {readOnly ? <ReadOnlyNote what="the inference table settings" /> : null}
        <Card
          title="Inference table"
          icon={Database}
          description="The AI gateway writes every request and its trace spans into two catalog tables in this workspace's lake. The tables are owned by the endpoint's creator; others read them with SELECT."
        >
          <div className="flex flex-col gap-4">
            <Checkbox
              id="inference-enabled"
              label="Log requests and traces to tables"
              hint="Payloads are capped at 1 MiB with a truncation flag. Turning this off stops the writes; the tables and their rows stay."
              disabled={readOnly}
              checked={draft.enabled}
              onChange={(e) => setDraft((d) => ({ ...d, enabled: e.target.checked }))}
            />
            {readOnly ? (
              <KeyValueList
                items={[
                  { label: "Catalog", value: draft.catalog || "-", mono: true },
                  { label: "Schema", value: draft.schema || "-", mono: true },
                  { label: "Table prefix", value: draft.prefix || "-", mono: true },
                ]}
              />
            ) : (
              <>
                <SchemaPicker
                  id="inference-location"
                  label="Location"
                  value={{ catalog: draft.catalog, schema: draft.schema }}
                  onChange={(next) => setDraft((d) => ({ ...d, ...next }))}
                  error={shown.location}
                  hint="Enabling needs CREATE TABLE on this schema, checked as you."
                />
                <Field id="inference-prefix" label="Table prefix" error={shown.prefix} hint={`${PREFIX_RULE} The tables are <prefix>_payload and <prefix>_traces.`}>
                  <Input id="inference-prefix" mono value={draft.prefix} aria-invalid={shown.prefix ? true : undefined} onChange={(e) => setDraft((d) => ({ ...d, prefix: e.target.value }))} />
                </Field>
              </>
            )}
            <div aria-label="Table names" className="flex flex-col gap-1 rounded-md bg-subtle p-3">
              <span className="text-xs font-medium text-foreground">Tables</span>
              {preview ? (
                <>
                  <span className="font-mono text-xs break-all text-foreground">{preview.payload}</span>
                  <span className="font-mono text-xs break-all text-foreground">{preview.traces}</span>
                </>
              ) : (
                <span className="text-xs text-muted">Pick a catalog, a schema and a valid prefix to see the table names.</span>
              )}
            </div>
          </div>
        </Card>
        {update.error ? (
          <div className="flex flex-col gap-1">
            <ErrorBanner error={update.error} />
            {hint ? <p className="text-xs text-muted">{hint}</p> : null}
          </div>
        ) : null}
        <div className="flex justify-end gap-2">
          {readOnly ? null : <Button onClick={() => setDraft(inferenceDraft(endpoint.config, endpoint.name))}>Reset</Button>}
          <GatedButton allowed={canManage} reason={MANAGE_REASON} type="submit" variant="primary" loading={update.isPending}>
            Save inference table
          </GatedButton>
        </div>
      </form>
      <Card title="Tables of this endpoint" icon={History} count={createdNames.length}>
        {createdNames.length === 0 ? (
          <p className="text-xs text-muted">None yet. The gateway creates the tables when the inference table is first enabled.</p>
        ) : (
          <div className="flex flex-col gap-2">
            <ul aria-label="Inference tables" className="flex flex-col gap-1.5">
              {created?.payload_table ? (
                <li className="flex flex-wrap items-center gap-2">
                  <span className="w-16 text-xs text-muted">Payload</span>
                  <TableLink fullName={created.payload_table} />
                </li>
              ) : null}
              {created?.traces_table ? (
                <li className="flex flex-wrap items-center gap-2">
                  <span className="w-16 text-xs text-muted">Traces</span>
                  <TableLink fullName={created.traces_table} />
                </li>
              ) : null}
            </ul>
            <p className="text-xs text-muted">
              Owned by {endpoint.creator}. Reading them needs SELECT; the Traces tab reads the traces table as you.
              {endpoint.config.inference_table?.enabled ? "" : " Writes are off; the tables keep what they hold."}
            </p>
          </div>
        )}
      </Card>
    </div>
  );
}
