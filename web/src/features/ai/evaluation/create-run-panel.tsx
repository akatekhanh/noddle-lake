"use client";

import { useState } from "react";
import { Button, Field, Input, Select, SlideOver, useToast } from "@/components/kit";
import type { EvaluationRun } from "@/lib/api/endpoints/ai-agents";
import { Refusal } from "../agents/refusal";
import { useServingEndpoints } from "../queries";
import { endpointTasks, reaches } from "../serving/model";
import { useCreateRun, useDatasets, useJobComputes } from "./queries";
import { hasRunErrors, runDraft, toRunBody, validateRun, type RunDraft } from "./run-form";
import { ScorerBuilder } from "./scorer-builder";
import { needsJudge } from "./scorers";

type Props = { open: boolean; onOpenChange: (open: boolean) => void; datasetId?: string; onCreated?: (run: EvaluationRun) => void };

/** Select value of "the workspace default" (Radix items cannot have an empty value). */
const DEFAULT = "default";

const RUN_ASK =
  "A run is checked as you: SELECT on the dataset's table, CREATE TABLE on its schema (for the results table), CAN_QUERY on the candidate and judge endpoints, and CAN_USE on the job compute.";

/**
 * "New run" in a slide-over: dataset, candidate endpoint, judge endpoint
 * (required once an LLM judge is among the scorers), scorers, label, max
 * rows and the job compute. The run is a job run as the caller.
 */
export function CreateRunPanel(props: Props) {
  return props.open ? <Panel {...props} /> : null;
}

function Panel({ open, onOpenChange, datasetId, onCreated }: Props) {
  const [draft, setDraft] = useState<RunDraft>(() => runDraft(datasetId));
  const [touched, setTouched] = useState(false);
  const datasets = useDatasets();
  const endpoints = useServingEndpoints();
  const computes = useJobComputes();
  const create = useCreateRun();
  const { toast } = useToast();
  const errors = validateRun(draft);
  const shown = touched ? errors : { scorers: {} };
  const set = (change: Partial<RunDraft>) => setDraft((d) => ({ ...d, ...change }));
  const queryable = (endpoints.data ?? []).filter((e) => reaches(e.caller_level, "CAN_QUERY"));
  const judges = queryable.filter((e) => endpointTasks(e).includes("chat"));
  const judging = needsJudge(draft.scorers);

  const submit = () => {
    setTouched(true);
    if (hasRunErrors(errors)) return;
    create.mutate(toRunBody(draft), {
      onSuccess: (run) => {
        toast({ title: "Run queued; its counts arrive when the job finishes." });
        onOpenChange(false);
        onCreated?.(run);
      },
    });
  };

  return (
    <SlideOver
      open={open}
      onOpenChange={onOpenChange}
      title="New evaluation run"
      subtitle="Calls the candidate for each example as you, scores every answer and writes one row per example to a results table next to the dataset."
      width="lg"
      dirty
      footer={
        <>
          <Button onClick={() => onOpenChange(false)}>Cancel</Button>
          <Button variant="primary" loading={create.isPending} onClick={submit}>
            Start run
          </Button>
        </>
      }
    >
      <form
        aria-label="Evaluation run"
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        <Field id="run-dataset" label="Dataset" required error={shown.datasetId}>
          <Select
            id="run-dataset"
            aria-label="Dataset"
            value={draft.datasetId}
            placeholder={datasets.data?.length === 0 ? "No datasets yet" : "Pick a dataset"}
            onValueChange={(value) => set({ datasetId: value })}
            options={(datasets.data ?? []).map((d) => ({ value: d.id, label: d.table }))}
          />
        </Field>
        <Field id="run-candidate" label="Candidate endpoint" required hint="Endpoints you hold CAN_QUERY on." error={shown.candidate}>
          <Select
            id="run-candidate"
            aria-label="Candidate endpoint"
            value={draft.candidate}
            placeholder={queryable.length === 0 ? "No endpoint you can query" : "Pick an endpoint"}
            onValueChange={(value) => set({ candidate: value })}
            options={queryable.map((e) => ({ value: e.name, label: e.name }))}
          />
        </Field>
        <Field
          id="run-judge"
          label="Judge endpoint"
          required={judging}
          optional={!judging}
          hint={judging ? "A chat endpoint you can query; LLM judges ask it for pass or fail with the gateway's own prompts." : "Not used: no LLM judge among the scorers."}
          error={shown.judge}
        >
          <Select
            id="run-judge"
            aria-label="Judge endpoint"
            value={draft.judge}
            disabled={!judging}
            placeholder={judges.length === 0 ? "No chat endpoint you can query" : "Pick an endpoint"}
            onValueChange={(value) => set({ judge: value })}
            options={judges.map((e) => ({ value: e.name, label: e.name }))}
          />
        </Field>
        <ScorerBuilder scorers={draft.scorers} errors={shown.scorers} listError={shown.scorerList} onChange={(scorers) => set({ scorers })} />
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <Field id="run-label" label="Label" optional hint="Names the run's column in the comparison." error={shown.label}>
            <Input id="run-label" value={draft.label} placeholder="v3 with search tool" onChange={(e) => set({ label: e.target.value })} />
          </Field>
          <Field id="run-max-rows" label="Max rows" hint="1 to 5000." error={shown.maxRows}>
            <Input id="run-max-rows" inputMode="numeric" value={draft.maxRows} aria-invalid={shown.maxRows ? true : undefined} onChange={(e) => set({ maxRows: e.target.value })} />
          </Field>
        </div>
        <Field id="run-compute" label="Job compute" hint="Computes you hold CAN_USE on.">
          <Select
            id="run-compute"
            aria-label="Job compute"
            value={draft.computeId || DEFAULT}
            onValueChange={(value) => set({ computeId: value === DEFAULT ? "" : value })}
            options={[{ value: DEFAULT, label: "The workspace's default" }, ...(computes.data ?? []).map((c) => ({ value: c.id, label: c.name }))]}
          />
        </Field>
        {create.error ? <Refusal error={create.error} privilege="the rights this run needs" securable="its dataset or endpoints" ask={RUN_ASK} /> : null}
        <button type="submit" hidden />
      </form>
    </SlideOver>
  );
}
