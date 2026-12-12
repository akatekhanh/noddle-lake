"use client";

import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, Select, Skeleton, useToast } from "@/components/kit";
import type { WorkflowParameter, WorkflowRun } from "@/lib/api/endpoints/workflows";
import { parameterValueError } from "../editor/draft";
import { useRunWorkflow, useWorkflow } from "../queries";

type Props = {
  /** The workflow to run; null keeps the dialog closed. */
  workflowId: string | null;
  onClose: () => void;
  onStarted?: (run: WorkflowRun) => void;
};

const DEFAULT = "__default";

function ValueInput({ parameter, value, onChange }: { parameter: WorkflowParameter; value: string; onChange: (value: string) => void }) {
  const id = `run-param-${parameter.name}`;
  if (parameter.type === "boolean") {
    return (
      <Select
        id={id}
        aria-label={parameter.name}
        value={value || DEFAULT}
        onValueChange={(next) => onChange(next === DEFAULT ? "" : next)}
        options={[
          { value: DEFAULT, label: parameter.default ? `Default (${parameter.default})` : "No value" },
          { value: "true", label: "true" },
          { value: "false", label: "false" },
        ]}
      />
    );
  }
  return <Input id={id} autoComplete="off" placeholder={parameter.default ?? "No default"} value={value} onChange={(event) => onChange(event.target.value)} />;
}

function RunForm({ workflowId, onClose, onStarted }: { workflowId: string; onClose: () => void; onStarted?: Props["onStarted"] }) {
  const workflow = useWorkflow(workflowId);
  const run = useRunWorkflow();
  const { toast } = useToast();
  const [values, setValues] = useState<Record<string, string>>({});
  const parameters = workflow.data?.parameters ?? [];
  const errors = Object.fromEntries(parameters.map((p) => [p.name, parameterValueError(p.type, values[p.name] ?? "")]));
  const invalid = Object.values(errors).some(Boolean);

  const start = () => {
    if (invalid) return;
    // Only values the caller typed are overrides; the rest keep their defaults.
    const overrides = Object.fromEntries(Object.entries(values).filter(([, v]) => v !== ""));
    run.mutate(
      { id: workflowId, parameters: Object.keys(overrides).length > 0 ? overrides : undefined },
      {
        onSuccess: (started) => {
          toast(
            started.state === "skipped"
              ? { title: "Run skipped.", description: "The workflow is already at its max concurrent runs; the run is recorded as skipped." }
              : { title: "Run started." },
          );
          onStarted?.(started);
          onClose();
        },
      },
    );
  };

  return (
    <Dialog
      open
      onOpenChange={(open) => !open && onClose()}
      title={workflow.data ? `Run ${workflow.data.name} now` : "Run now"}
      description={`Starts a manual run as ${workflow.data?.run_as ?? "the run-as principal"}.`}
      dismissible={Object.keys(values).length === 0}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" loading={run.isPending} disabled={!workflow.data || invalid} onClick={start}>
            Run now
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-3"
        onSubmit={(event) => {
          event.preventDefault();
          start();
        }}
      >
        {workflow.error ? <ErrorBanner error={workflow.error} /> : null}
        {!workflow.data && !workflow.error ? <Skeleton className="h-16 w-full" /> : null}
        {workflow.data && parameters.length === 0 ? <p className="text-[13px] text-foreground">This workflow has no parameters.</p> : null}
        {parameters.length > 0 ? <p className="text-xs text-muted">Leave a value empty to use its default.</p> : null}
        {parameters.map((parameter) => (
          <Field key={parameter.name} id={`run-param-${parameter.name}`} label={`${parameter.name} (${parameter.type})`} error={errors[parameter.name]}>
            <ValueInput parameter={parameter} value={values[parameter.name] ?? ""} onChange={(value) => setValues((v) => ({ ...v, [parameter.name]: value }))} />
          </Field>
        ))}
        {run.error ? <ErrorBanner error={run.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

/** Run now with parameter overrides (runWorkflow, CAN_MANAGE_RUN). */
export function RunNowDialog({ workflowId, onClose, onStarted }: Props) {
  return workflowId ? <RunForm key={workflowId} workflowId={workflowId} onClose={onClose} onStarted={onStarted} /> : null;
}
