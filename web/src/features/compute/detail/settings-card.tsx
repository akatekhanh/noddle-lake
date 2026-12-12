"use client";

import { useState } from "react";
import { Button, Card, ErrorBanner, Field, Input, Select, useToast } from "@/components/kit";
import type { Compute, ComputeSize, UpdateCompute } from "@/lib/api/endpoints/compute";
import { SIZES } from "../model";
import { useUpdateCompute } from "../queries";

type Draft = { name: string; size: ComputeSize | null; maxWorkers: string; autoStop: string };

function draftOf(compute: Compute): Draft {
  return { name: compute.name, size: compute.size ?? null, maxWorkers: String(compute.max_workers ?? 1), autoStop: String(compute.auto_stop_minutes ?? 0) };
}

const WHOLE = /^\d+$/;

/** Only the fields that changed, or null when the draft is invalid. */
function changes(compute: Compute, draft: Draft): { body: UpdateCompute; errors: Record<string, string> } {
  const errors: Record<string, string> = {};
  const body: UpdateCompute = {};
  if (draft.name.trim() === "") errors.name = "Enter a name.";
  else if (draft.name.trim() !== compute.name) body.name = draft.name.trim();
  if (compute.run_mode === "managed") {
    if (draft.size && draft.size !== compute.size) body.size = draft.size;
    if (!WHOLE.test(draft.maxWorkers) || Number(draft.maxWorkers) < 1) errors.maxWorkers = "A whole number, 1 or more.";
    else if (Number(draft.maxWorkers) !== compute.max_workers) body.max_workers = Number(draft.maxWorkers);
    if (!WHOLE.test(draft.autoStop)) errors.autoStop = "A whole number of minutes; 0 never stops.";
    else if (Number(draft.autoStop) !== compute.auto_stop_minutes) body.auto_stop_minutes = Number(draft.autoStop);
  }
  return { body, errors };
}

/**
 * Rename and resize (CAN_MANAGE): name, and for managed computes size, max
 * workers and auto-stop. Engine, kind and run mode are fixed. A running
 * managed compute applies a new size on its next worker.
 */
export function SettingsCard({ compute }: { compute: Compute }) {
  const [draft, setDraft] = useState<Draft>(() => draftOf(compute));
  const [touched, setTouched] = useState(false);
  const update = useUpdateCompute(compute.id);
  const { toast } = useToast();
  const { body, errors } = changes(compute, draft);
  const shown = touched ? errors : {};
  const dirty = Object.keys(body).length > 0;
  const managed = compute.run_mode === "managed";
  const set = (patch: Partial<Draft>) => setDraft((current) => ({ ...current, ...patch }));

  const save = () => {
    setTouched(true);
    if (Object.keys(errors).length > 0 || !dirty) return;
    update.mutate(body, {
      onSuccess: (next) => {
        toast({ title: `${next.name} updated.` });
        setDraft(draftOf(next));
        setTouched(false);
      },
    });
  };

  return (
    <Card
      title="Settings"
      description={managed ? "A new size applies on the compute's next worker." : "An attached compute's size and workers are its own cluster's."}
      footer={
        <div className="flex justify-end gap-2">
          <Button size="sm" disabled={!dirty || update.isPending} onClick={() => setDraft(draftOf(compute))}>
            Reset
          </Button>
          <Button size="sm" variant="primary" loading={update.isPending} disabled={!dirty} onClick={save}>
            Save changes
          </Button>
        </div>
      }
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          save();
        }}
      >
        <Field id="settings-name" label="Name" error={shown.name}>
          <Input id="settings-name" value={draft.name} autoComplete="off" aria-invalid={shown.name ? true : undefined} onChange={(e) => set({ name: e.target.value })} />
        </Field>
        {managed ? (
          <>
            <Field id="settings-size" label="Size">
              <Select id="settings-size" aria-label="Size" value={draft.size ?? ""} onValueChange={(size) => set({ size: size as ComputeSize })} options={SIZES.map((s) => ({ value: s.name, label: `${s.name} - ${s.threads} threads, ${s.memoryGb} GB` }))} />
            </Field>
            <div className="grid gap-4 sm:grid-cols-2">
              <Field id="settings-max-workers" label="Max workers" error={shown.maxWorkers}>
                <Input id="settings-max-workers" inputMode="numeric" value={draft.maxWorkers} aria-invalid={shown.maxWorkers ? true : undefined} onChange={(e) => set({ maxWorkers: e.target.value })} />
              </Field>
              <Field id="settings-auto-stop" label="Auto-stop (minutes)" hint="0 never stops." error={shown.autoStop}>
                <Input id="settings-auto-stop" inputMode="numeric" value={draft.autoStop} aria-invalid={shown.autoStop ? true : undefined} onChange={(e) => set({ autoStop: e.target.value })} />
              </Field>
            </div>
          </>
        ) : null}
        {update.error ? <ErrorBanner error={update.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Card>
  );
}
