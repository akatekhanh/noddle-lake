"use client";

import { useMemo, useState } from "react";
import { Button, Checkbox, ErrorBanner, Field, Input, Select, SlideOver, useToast } from "@/components/kit";
import { ObjectIcon } from "@/components/patterns";
import { describeCron, parseCron } from "@/features/workflows/cron";
import { useSchemas } from "@/features/catalog/queries";
import { isApiError } from "@/lib/api/errors";
import type { QualityMonitor } from "@/lib/api/endpoints/quality";
import type { TableInfo } from "@/lib/api/types";
import { emptyForm, fromDefinition, toDefinition, validateForm, type FormColumn, type FormState } from "./form-model";
import { AlertsSection, ColumnsSection, CustomMetricsSection, ModeSection, SlicingSection } from "./form-sections";
import { useCreateQualityMonitor, useUpdateQualityMonitor } from "./queries";

// The monitor setup form in a slide-over: create (output schema chosen once)
// or edit (every field but the output schema). The browser checks presence
// and shapes; the server checks expressions, columns and privileges and
// names the field, which is shown inline - never a raw stack.

type Props = { table: TableInfo; fullName: string; monitor: QualityMonitor | null; open: boolean; onOpenChange: (open: boolean) => void };

/** The server's refusal as one line of the form, or null for errors the banner shows. */
export function serverProblem(error: unknown, catalog: string, schema: string): string | null {
  if (!isApiError(error)) return null;
  if (error.code === "INVALID_PARAMETER_VALUE" || error.code === "FAILED_PRECONDITION") return error.detail || error.title;
  if (error.code === "ALREADY_EXISTS") return "This table already has a monitor. Reload the tab to see it.";
  if (error.code === "PERMISSION_DENIED") {
    return `Creating or changing a monitor needs MANAGE on the table, and creating one also CREATE TABLE on schema ${catalog}.${schema} (with USE CATALOG and USE SCHEMA). Ask the owner or a catalog admin.`;
  }
  return null;
}

export function MonitorForm({ table, fullName, monitor, open, onOpenChange }: Props) {
  const columns: FormColumn[] = useMemo(() => (table.columns ?? []).map((c) => ({ name: c.name ?? "", type: c.type_name ?? c.type_text ?? "" })).filter((c) => c.name !== ""), [table.columns]);
  const initial = useMemo(() => (monitor ? fromDefinition(monitor.definition, columns) : emptyForm(columns, "")), [monitor, columns]);
  const [form, setForm] = useState<FormState>(initial);
  const [submitted, setSubmitted] = useState(false);
  const creating = monitor === null;
  const schemas = useSchemas(table.catalog_name);
  const create = useCreateQualityMonitor(fullName);
  const update = useUpdateQualityMonitor(fullName);
  const mutation = creating ? create : update;
  const { toast } = useToast();
  const errors = submitted ? validateForm(form, { catalog: table.catalog_name, creating }) : {};
  const set = (patch: Partial<FormState>) => {
    setForm((f) => ({ ...f, ...patch }));
    if (mutation.error) mutation.reset();
  };
  const problem = serverProblem(mutation.error, table.catalog_name, form.outputSchema || "<output schema>");
  const parsedCron = form.scheduled ? parseCron(form.cron) : null;

  const submit = () => {
    setSubmitted(true);
    const found = validateForm(form, { catalog: table.catalog_name, creating });
    if (Object.keys(found).length > 0) return;
    const def = toDefinition(form);
    const done = { onSuccess: () => {
      toast({ title: creating ? `Monitor created on ${fullName}.` : `Monitor on ${fullName} updated.` });
      onOpenChange(false);
    } };
    if (creating) create.mutate({ ...def, output_schema_name: form.outputSchema.trim() }, done);
    else update.mutate({ ...def, output_schema_name: monitor.definition.output_schema_name }, done);
  };

  const schemaOptions = (schemas.data ?? []).map((s) => ({ value: s.name, label: s.name }));
  return (
    <SlideOver
      open={open}
      onOpenChange={onOpenChange}
      title={creating ? "Create quality monitor" : "Edit quality monitor"}
      subtitle={creating ? `Profile and drift metrics of ${fullName}. You become the owner of the monitor and its two metric tables.` : `Changes apply from the next refresh of ${fullName}.`}
      icon={<ObjectIcon kind="table" size="md" />}
      width="lg"
      expandable
      dirty={JSON.stringify(form) !== JSON.stringify(initial)}
      footer={
        <div className="flex justify-end gap-2">
          <Button onClick={() => onOpenChange(false)}>Cancel</Button>
          <Button variant="primary" loading={mutation.isPending} onClick={submit}>
            {creating ? "Create" : "Save"}
          </Button>
        </div>
      }
    >
      <form
        className="flex flex-col gap-5"
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        {creating ? (
          <Field id="quality-output" label="Output schema" required error={errors.outputSchema} hint={`A schema of catalog ${table.catalog_name}; needs CREATE TABLE on it. ${table.name}_profile_metrics and ${table.name}_drift_metrics are created there.`}>
            <Select id="quality-output" aria-label="Output schema" value={form.outputSchema} onValueChange={(outputSchema) => set({ outputSchema })} options={schemaOptions} placeholder={schemas.isPending ? "Loading schemas..." : "Choose a schema"} />
          </Field>
        ) : (
          <Field id="quality-output" label="Output schema" hint="Fixed at creation.">
            <Input id="quality-output" value={`${table.catalog_name}.${monitor.definition.output_schema_name ?? ""}`} readOnly mono />
          </Field>
        )}
        <ModeSection form={form} set={set} columns={columns} errors={errors} />
        <ColumnsSection form={form} set={set} columns={columns} errors={errors} />
        <SlicingSection form={form} set={set} columns={columns} errors={errors} />
        <Field id="quality-baseline" label="Baseline table" optional error={errors.baselineTable} hint={`catalog.schema.table in ${table.catalog_name} with the monitored columns; drift against it covers the whole table.`}>
          <Input id="quality-baseline" value={form.baselineTable} onChange={(e) => set({ baselineTable: e.target.value })} placeholder={`${table.catalog_name}.schema.table`} mono />
        </Field>
        <Field id="quality-schedule" label="Schedule" optional error={errors.cron} hint={parsedCron?.ok ? describeCron(parsedCron.spec, form.timezone) : "Without a schedule, refresh it by hand."}>
          <div id="quality-schedule" className="flex flex-col gap-2">
            <Checkbox label="Refresh on a schedule" checked={form.scheduled} onChange={(e) => set({ scheduled: e.target.checked })} />
            {form.scheduled ? (
              <div className="grid gap-2 sm:grid-cols-[1fr_12rem_auto] sm:items-center">
                <Input aria-label="Cron expression" value={form.cron} onChange={(e) => set({ cron: e.target.value })} mono />
                <Input aria-label="Timezone" value={form.timezone} onChange={(e) => set({ timezone: e.target.value })} />
                <Checkbox label="Paused" checked={form.paused} onChange={(e) => set({ paused: e.target.checked })} />
              </div>
            ) : null}
          </div>
        </Field>
        <CustomMetricsSection form={form} set={set} columns={columns} errors={errors} />
        <AlertsSection form={form} set={set} columns={columns} errors={errors} />
        {problem ? (
          <div role="alert" className="rounded-md border border-border bg-subtle px-3 py-2 text-xs leading-5">
            <p className="font-semibold text-ink">{creating ? "The monitor was not created" : "The monitor was not saved"}</p>
            <p className="text-foreground">{problem}</p>
          </div>
        ) : mutation.error ? (
          <ErrorBanner error={mutation.error} onDismiss={() => mutation.reset()} />
        ) : null}
        <button type="submit" hidden />
      </form>
    </SlideOver>
  );
}
