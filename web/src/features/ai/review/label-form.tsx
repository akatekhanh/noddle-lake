"use client";

import { ThumbsDown, ThumbsUp } from "lucide-react";
import { useState } from "react";
import { Button, Field, Select, Textarea, useToast } from "@/components/kit";
import { GatedButton } from "@/components/patterns";
import { holdsPrivilege } from "@/features/permissions/privileges";
import { useEffectivePermissions } from "@/features/permissions/queries";
import { QUERY_REASON } from "../agents/agent-chat";
import { Refusal } from "../agents/refusal";
import { useDatasets } from "../evaluation/queries";
import { emptyLabel, toAssessment, validateLabel, type LabelDraft } from "./label";
import { useCreateAssessment } from "./queries";

const NONE = "none";

type Props = {
  endpoint: string;
  traceId: string;
  exchange: { request?: string | null; response?: string | null };
  /** Whether the caller holds CAN_QUERY on the endpoint (labels are written as a call to it). */
  canQuery: boolean;
  /** Start with this rating (the chat's thumbs). */
  initialRating?: "up" | "down";
  onSaved?: () => void;
};

/**
 * Label one trace: thumbs up or down, a rationale, an expected answer, and
 * optionally a dataset to add the example to (MODIFY on its table). The
 * label is written by the AI gateway next to the endpoint's traces.
 */
export function LabelForm({ endpoint, traceId, exchange, canQuery, initialRating, onSaved }: Props) {
  const [draft, setDraft] = useState<LabelDraft>(() => ({ ...emptyLabel(), rating: initialRating ?? null }));
  const [touched, setTouched] = useState(false);
  const datasets = useDatasets();
  const effective = useEffectivePermissions("table", draft.dataset, "", draft.dataset !== "");
  const canAppend = holdsPrivilege(effective.data, "MODIFY");
  const create = useCreateAssessment(endpoint);
  const { toast } = useToast();
  const errors = touched ? validateLabel(draft) : {};
  const set = (change: Partial<LabelDraft>) => setDraft((d) => ({ ...d, ...change }));
  const datasetBlocked = draft.dataset !== "" && !canAppend;
  // MODIFY on the picked dataset is still loading: the button says it is checking, not that MODIFY is missing.
  const checking = canQuery && draft.dataset !== "" && effective.isPending;
  const allowed = canQuery && !datasetBlocked;
  const reason = !canQuery ? QUERY_REASON : `Adding to ${draft.dataset} needs MODIFY on it; pick no dataset to label only.`;

  const submit = () => {
    setTouched(true);
    if (Object.keys(validateLabel(draft)).length > 0 || !allowed || checking) return;
    create.mutate(toAssessment(traceId, draft, exchange), {
      onSuccess: (result) => {
        toast({ title: result.appended_to ? `Label saved and the example added to ${result.appended_to}.` : "Label saved." });
        setDraft(emptyLabel());
        setTouched(false);
        onSaved?.();
      },
    });
  };

  return (
    <form
      aria-label="Label"
      className="flex flex-col gap-3"
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
    >
      <div className="flex flex-col gap-1">
        <span className="text-xs font-medium text-foreground">Rating</span>
        <div role="group" aria-label="Rating" className="flex gap-2">
          <Button size="sm" icon={ThumbsUp} variant={draft.rating === "up" ? "primary" : "secondary"} aria-pressed={draft.rating === "up"} onClick={() => set({ rating: "up" })}>
            Good
          </Button>
          <Button size="sm" icon={ThumbsDown} variant={draft.rating === "down" ? "primary" : "secondary"} aria-pressed={draft.rating === "down"} onClick={() => set({ rating: "down" })}>
            Bad
          </Button>
        </div>
        {errors.rating ? (
          <p role="alert" className="text-xs text-destructive">
            {errors.rating}
          </p>
        ) : null}
      </div>
      <Field id={`label-rationale-${traceId}`} label="Rationale" optional error={errors.rationale}>
        <Textarea id={`label-rationale-${traceId}`} rows={3} value={draft.rationale} placeholder="What is right or wrong with the answer" onChange={(e) => set({ rationale: e.target.value })} />
      </Field>
      <Field id={`label-expected-${traceId}`} label="Expected answer" optional hint="What the agent should have answered." error={errors.expected}>
        <Textarea id={`label-expected-${traceId}`} rows={3} value={draft.expected} onChange={(e) => set({ expected: e.target.value })} />
      </Field>
      <Field
        id={`label-dataset-${traceId}`}
        label="Add to dataset"
        optional
        hint="Adds the question with the expected answer (else the answer, when rated good) as an example, written as you."
      >
        <Select
          id={`label-dataset-${traceId}`}
          aria-label="Add to dataset"
          value={draft.dataset || NONE}
          onValueChange={(value) => set({ dataset: value === NONE ? "" : value })}
          options={[{ value: NONE, label: "No dataset" }, ...(datasets.data ?? []).map((d) => ({ value: d.table, label: d.table }))]}
        />
      </Field>
      {create.error ? (
        <Refusal
          error={create.error}
          privilege={draft.dataset ? "CAN_QUERY or MODIFY" : "CAN_QUERY"}
          securable={draft.dataset ? `${endpoint} or ${draft.dataset}` : endpoint}
          ask="Labels need CAN_QUERY on the endpoint; adding to a dataset also needs MODIFY on its table."
        />
      ) : null}
      <div className="flex justify-end">
        <GatedButton allowed={allowed} checking={checking} reason={reason} type="submit" variant="primary" loading={create.isPending}>
          Save label
        </GatedButton>
      </div>
    </form>
  );
}
