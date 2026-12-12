"use client";

import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, useToast } from "@/components/kit";
import type { ComputePolicy, ComputeSize } from "@/lib/api/types";
import { useCreateComputePolicy, useUpdateComputePolicy } from "../queries";

type Props = {
  workspaceId: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** Edit this policy (updateComputePolicy) instead of creating one. Mount the dialog per policy. */
  policy?: ComputePolicy | null;
};

type Engine = NonNullable<ComputePolicy["engines"]>[number];
const ENGINES: Engine[] = ["duckdb", "spark", "trino"];
const SIZES: ComputeSize[] = ["2X-Small", "X-Small", "Small", "Medium", "Large"];

function Checks<T extends string>({ legend, options, value, onChange }: { legend: string; options: T[]; value: T[]; onChange: (next: T[]) => void }) {
  return (
    <fieldset>
      <legend className="mb-1 text-xs font-medium text-foreground">{legend}</legend>
      <div className="flex flex-wrap gap-x-4 gap-y-1">
        {options.map((option) => (
          <label key={option} className="flex items-center gap-1.5 text-[13px] text-foreground">
            <input
              type="checkbox"
              className="accent-accent"
              checked={value.includes(option)}
              onChange={(event) => onChange(event.target.checked ? [...value, option] : value.filter((v) => v !== option))}
            />
            {option}
          </label>
        ))}
      </div>
    </fieldset>
  );
}

function formOf(policy: ComputePolicy | null | undefined) {
  if (!policy) return { name: "", engines: ["duckdb"] as Engine[], sizes: ["2X-Small", "X-Small", "Small"] as ComputeSize[], maxWorkers: "4", autoStop: "60", serverless: true };
  return {
    name: policy.name,
    engines: (policy.engines ?? []) as Engine[],
    sizes: (policy.sizes ?? []) as ComputeSize[],
    maxWorkers: policy.max_workers !== undefined ? String(policy.max_workers) : "",
    autoStop: policy.max_auto_stop_minutes !== undefined ? String(policy.max_auto_stop_minutes) : "",
    serverless: policy.allow_serverless ?? false,
  };
}

/**
 * A compute policy (workspace admins): limits that computes created under it
 * must meet. With `policy` it edits that one; computes already under it keep
 * running and are checked on their next start or resize.
 */
export function CreatePolicyDialog({ workspaceId, open, onOpenChange, policy }: Props) {
  const editing = Boolean(policy?.id);
  const empty = formOf(policy);
  const [form, setForm] = useState(empty);
  const [touched, setTouched] = useState(false);
  const createPolicy = useCreateComputePolicy(workspaceId);
  const updatePolicy = useUpdateComputePolicy(workspaceId);
  const create = editing ? updatePolicy : createPolicy;
  const { toast } = useToast();
  const set = (patch: Partial<typeof empty>) => setForm((current) => ({ ...current, ...patch }));
  const workers = Number(form.maxWorkers);
  const autoStop = Number(form.autoStop);
  const errors = {
    name: touched && form.name.trim() === "" ? "Enter a policy name." : null,
    engines: touched && form.engines.length === 0 ? "Allow at least one engine." : null,
    workers: touched && !(Number.isInteger(workers) && workers >= 1) ? "Enter a whole number of at least 1." : null,
    autoStop: touched && !(Number.isInteger(autoStop) && autoStop >= 0) ? "Enter minutes, 0 or more." : null,
  };

  const close = (next: boolean) => {
    if (!next) {
      setForm(empty);
      setTouched(false);
      create.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (form.name.trim() === "" || form.engines.length === 0 || !(Number.isInteger(workers) && workers >= 1) || !(Number.isInteger(autoStop) && autoStop >= 0)) return;
    const body: ComputePolicy = {
      name: form.name.trim(),
      engines: form.engines,
      sizes: form.sizes,
      max_workers: workers,
      allow_serverless: form.serverless,
      max_auto_stop_minutes: autoStop,
    };
    if (editing && policy?.id) {
      updatePolicy.mutate(
        { id: policy.id, policy: body },
        {
          onSuccess: (saved) => {
            toast({ title: `Compute policy ${saved.name} updated. Computes under it are checked on their next start or resize.` });
            close(false);
          },
        },
      );
      return;
    }
    createPolicy.mutate(body, {
      onSuccess: (created) => {
        toast({ title: `Compute policy ${created.name} created. Grant CAN_USE to let members create computes under it.` });
        close(false);
      },
    });
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title={editing ? "Edit compute policy" : "Create compute policy"}
      description={
        editing ? "Computes already under the policy keep running; the new limits apply on their next start or resize." : "Computes created under the policy must stay within these limits."
      }
      dismissible={JSON.stringify(form) === JSON.stringify(empty)}
      footer={
        <>
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button variant="primary" loading={create.isPending} onClick={submit}>
            {editing ? "Save" : "Create"}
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
        <Field id="policy-name" label="Name" error={errors.name}>
          <Input id="policy-name" value={form.name} onChange={(event) => set({ name: event.target.value })} aria-invalid={errors.name ? true : undefined} />
        </Field>
        <Checks legend="Engines" options={ENGINES} value={form.engines} onChange={(engines) => set({ engines })} />
        {errors.engines ? (
          <p role="alert" className="-mt-3 text-xs text-destructive">
            {errors.engines}
          </p>
        ) : null}
        <Checks legend="Sizes" options={SIZES} value={form.sizes} onChange={(sizes) => set({ sizes })} />
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <Field id="policy-workers" label="Max workers" error={errors.workers}>
            <Input id="policy-workers" inputMode="numeric" value={form.maxWorkers} onChange={(event) => set({ maxWorkers: event.target.value })} />
          </Field>
          <Field id="policy-autostop" label="Max auto-stop (minutes)" hint="0 = never stops on its own." error={errors.autoStop}>
            <Input id="policy-autostop" inputMode="numeric" value={form.autoStop} onChange={(event) => set({ autoStop: event.target.value })} />
          </Field>
        </div>
        <label className="flex items-center gap-2 text-[13px] text-foreground">
          <input type="checkbox" className="accent-accent" checked={form.serverless} onChange={(event) => set({ serverless: event.target.checked })} />
          Allow serverless computes
        </label>
        {create.error ? <ErrorBanner error={create.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}
