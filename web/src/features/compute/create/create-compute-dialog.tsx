"use client";

import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, Select, Skeleton, useToast } from "@/components/kit";
import { isApiError } from "@/lib/api/errors";
import type { Compute, RunMode } from "@/lib/api/endpoints/compute";
import { ENGINE_LABEL, KIND_LABEL, KNOWN_ENGINES, managedUnavailable, managedUnavailableNote, RUN_MODE_LABEL, serverlessAllowed, SIZES } from "../model";
import { useCreateCompute, useEngines, useIsHybridAccount } from "../queries";
import { EnginePicker } from "./engine-picker";
import { INITIAL_FORM, toBody, validate, withEngine, type ComputeForm } from "./form";

type Props = { open: boolean; onOpenChange: (open: boolean) => void; onCreated: (compute: Compute) => void };

/** What to do about a refusal, under the server's own message. */
const REFUSAL_HINT: Record<string, string> = {
  PERMISSION_DENIED: "Creating compute needs WORKSPACE_ADMIN or the workspace setting that lets members create it, and an engine enabled for the account.",
  INVALID_PARAMETER_VALUE: "The account's compute policies limit sizes, max workers and serverless; pick values inside them.",
  RESOURCE_EXHAUSTED: "The account's quota caps its concurrent workers; lower max workers or stop another compute.",
};

const RUN_MODES: RunMode[] = ["managed", "attached"];

/**
 * Create a compute in this workspace: an engine the account may use, a kind
 * that engine supports, managed or attached, and for managed computes the
 * placement, size, max workers and auto-stop. The creator becomes IS_OWNER.
 */
export function CreateComputeDialog({ open, onOpenChange, onCreated }: Props) {
  const [form, setForm] = useState<ComputeForm>(INITIAL_FORM);
  const [touched, setTouched] = useState(false);
  const engines = useEngines();
  const hybrid = useIsHybridAccount();
  const create = useCreateCompute();
  const { toast } = useToast();
  const errors = touched ? validate(form) : {};
  const engine = engines.data?.find((e) => e.name === form.engine) ?? KNOWN_ENGINES[form.engine];
  const managed = form.runMode === "managed";
  const set = (patch: Partial<ComputeForm>) => setForm((current) => ({ ...current, ...patch }));

  const close = (next: boolean) => {
    if (!next) {
      setForm(INITIAL_FORM);
      setTouched(false);
      create.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (Object.keys(validate(form)).length > 0) return;
    create.mutate(toBody(form, hybrid), {
      onSuccess: (compute) => {
        toast({ title: `Compute ${compute.name} created, stopped until its first job or query.` });
        close(false);
        onCreated(compute);
      },
    });
  };

  const runModeOptions = RUN_MODES.map((mode) => ({
    value: mode,
    label: managedUnavailable(form.engine, mode) ? `${RUN_MODE_LABEL[mode]} (not available yet)` : RUN_MODE_LABEL[mode],
    disabled: !engine.run_modes.includes(mode) || managedUnavailable(form.engine, mode),
  }));
  const runModeHint =
    form.engine === "duckdb"
      ? "DuckDB runs managed in this workspace's data plane."
      : managedUnavailableNote(form.engine);

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Create compute"
      description="A job pool or SQL warehouse in this workspace. You become its owner; it starts on its first job or query."
      dismissible={form.name === ""}
      footer={
        <>
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button variant="primary" loading={create.isPending} disabled={!engines.data} onClick={submit}>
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
        <Field id="compute-name" label="Name" hint="Unique in the workspace." error={errors.name}>
          <Input id="compute-name" value={form.name} autoComplete="off" aria-invalid={errors.name ? true : undefined} onChange={(e) => set({ name: e.target.value })} />
        </Field>
        {engines.data ? (
          <EnginePicker engines={engines.data} value={form.engine} onChange={(info) => setForm((current) => withEngine(current, info))} />
        ) : engines.error ? (
          <ErrorBanner error={engines.error} onRetry={() => void engines.refetch()} />
        ) : (
          <Skeleton className="h-16 w-full" />
        )}
        <div className="grid gap-4 sm:grid-cols-2">
          <Field id="compute-kind" label="Kind" hint={engine.kinds.length === 1 ? `${ENGINE_LABEL[form.engine]} runs ${KIND_LABEL[engine.kinds[0]!].toLowerCase()}s only.` : undefined}>
            <Select id="compute-kind" aria-label="Kind" value={form.kind} onValueChange={(kind) => set({ kind: kind as ComputeForm["kind"] })} options={engine.kinds.map((k) => ({ value: k, label: KIND_LABEL[k] }))} />
          </Field>
          <Field id="compute-run-mode" label="Run mode" hint={runModeHint} error={errors.runMode}>
            <Select id="compute-run-mode" aria-label="Run mode" value={form.runMode} onValueChange={(mode) => set({ runMode: mode as RunMode, placement: "classic" })} options={runModeOptions} />
          </Field>
        </div>
        {managed ? <ManagedFields form={form} errors={errors} hybrid={hybrid} set={set} /> : <AttachedNote engine={ENGINE_LABEL[form.engine]} />}
        {create.error ? (
          <div className="flex flex-col gap-1">
            <ErrorBanner error={create.error} />
            {isApiError(create.error) && REFUSAL_HINT[create.error.code] ? <p className="text-xs text-muted">{REFUSAL_HINT[create.error.code]}</p> : null}
          </div>
        ) : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

type ManagedProps = { form: ComputeForm; errors: ReturnType<typeof validate>; hybrid: boolean; set: (patch: Partial<ComputeForm>) => void };

function ManagedFields({ form, errors, hybrid, set }: ManagedProps) {
  const serverless = serverlessAllowed(form.engine, form.runMode, false);
  return (
    <>
      {hybrid ? null : (
        <Field id="compute-placement" label="Placement" hint={serverless ? "Serverless runs each job in its own sandbox on a pool the platform scales." : "Serverless runs DuckDB only."}>
          <Select
            id="compute-placement"
            aria-label="Placement"
            value={form.placement}
            onValueChange={(placement) => set({ placement: placement as ComputeForm["placement"] })}
            options={[
              { value: "classic", label: "Classic (this workspace's data plane)" },
              { value: "serverless", label: "Serverless", disabled: !serverless },
            ]}
          />
        </Field>
      )}
      <Field id="compute-size" label="Size" hint="One worker's threads and memory.">
        <Select id="compute-size" aria-label="Size" value={form.size} onValueChange={(size) => set({ size: size as ComputeForm["size"] })} options={SIZES.map((s) => ({ value: s.name, label: `${s.name} - ${s.threads} threads, ${s.memoryGb} GB` }))} />
      </Field>
      <div className="grid gap-4 sm:grid-cols-2">
        <Field id="compute-max-workers" label="Max workers" hint="Jobs that run at once; more wait in submit order." error={errors.maxWorkers}>
          <Input id="compute-max-workers" inputMode="numeric" value={form.maxWorkers} aria-invalid={errors.maxWorkers ? true : undefined} onChange={(e) => set({ maxWorkers: e.target.value })} />
        </Field>
        <Field id="compute-auto-stop" label="Auto-stop (minutes)" hint="Idle minutes before it stops; 0 never stops." error={errors.autoStop}>
          <Input id="compute-auto-stop" inputMode="numeric" value={form.autoStop} aria-invalid={errors.autoStop ? true : undefined} onChange={(e) => set({ autoStop: e.target.value })} />
        </Field>
      </div>
    </>
  );
}

function AttachedNote({ engine }: { engine: string }) {
  return (
    <p role="note" className="rounded-md border border-border bg-subtle px-3 py-2 text-xs text-foreground">
      Your own {engine} cluster plugs into the catalog. Creating it also creates its compute principal; grant that principal catalog privileges,
      then copy the connection settings and a one-time secret from the compute&apos;s Connection tab. We never connect to the cluster.
    </p>
  );
}
