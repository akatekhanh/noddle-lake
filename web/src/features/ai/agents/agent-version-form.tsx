"use client";

import { useState } from "react";
import { Button, Field, Input, Select, SlideOver, Textarea, useToast } from "@/components/kit";
import { useWarehouses } from "@/features/sql/queries";
import type { AgentConfig } from "@/lib/api/endpoints/ai-agents";
import type { ModelVersion } from "@/lib/api/types";
import { useServingEndpoints } from "../queries";
import { reaches } from "../serving/model";
import { chatModelEndpoints } from "./agent-endpoints";
import { agentDraft, hasAgentErrors, MAX_PROMPT, toAgentConfig, validateAgent, type AgentDraft } from "./agent-form";
import { useCreateAgentVersion } from "./queries";
import { Refusal } from "./refusal";
import { ToolsEditor } from "./tools-editor";

/** Select value of "no warehouse named" (Radix items cannot have an empty value). */
const ANY = "default";

type Props = {
  model: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** Start from this definition (the newest agent version's), else empty. */
  from?: AgentConfig | null;
  onCreated?: (version: ModelVersion) => void;
};

/**
 * "New agent version" of a registered model in a slide-over: system prompt,
 * chat endpoint, tools, max steps (1-20), temperature and warehouse. The
 * version is READY at once and never changes; a changed agent is a new
 * version. Needs CREATE MODEL VERSION on the model.
 */
export function AgentVersionForm(props: Props) {
  return props.open ? <Form key={props.model} {...props} /> : null;
}

function Form({ model, open, onOpenChange, from, onCreated }: Props) {
  const [draft, setDraft] = useState<AgentDraft>(() => agentDraft(from));
  const [touched, setTouched] = useState(false);
  const endpoints = useServingEndpoints();
  const warehouses = useWarehouses();
  const create = useCreateAgentVersion(model);
  const { toast } = useToast();
  const errors = validateAgent(draft);
  const shown = touched ? errors : { tools: {} };
  const set = (change: Partial<AgentDraft>) => setDraft((d) => ({ ...d, ...change }));

  const chatOptions = chatModelEndpoints(endpoints.data).map((e) => ({
    value: e.name,
    label: e.name,
    hint: reaches(e.caller_level, "CAN_QUERY") ? undefined : "no CAN_QUERY for you",
  }));
  if (draft.chatEndpoint && !chatOptions.some((o) => o.value === draft.chatEndpoint)) chatOptions.unshift({ value: draft.chatEndpoint, label: draft.chatEndpoint, hint: undefined });
  const warehouseOptions = [{ value: ANY, label: "The caller's first usable warehouse" }, ...(warehouses.data ?? []).map((w) => ({ value: w.id, label: w.name }))];

  const submit = () => {
    setTouched(true);
    if (hasAgentErrors(errors)) return;
    create.mutate(
      { agent: toAgentConfig(draft), comment: draft.comment.trim() || undefined },
      {
        onSuccess: (version) => {
          toast({ title: `Agent version ${version.version} registered; it is ready to serve.` });
          onOpenChange(false);
          onCreated?.(version);
        },
      },
    );
  };

  return (
    <SlideOver
      open={open}
      onOpenChange={onOpenChange}
      title="New agent version"
      subtitle={`Of ${model}. A version never changes: edit the agent by registering the next one.`}
      width="lg"
      dirty
      footer={
        <>
          <Button onClick={() => onOpenChange(false)}>Cancel</Button>
          <Button variant="primary" loading={create.isPending} onClick={submit}>
            Register
          </Button>
        </>
      }
    >
      <form
        aria-label="Agent definition"
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        <Field
          id="agent-chat-endpoint"
          label="Chat endpoint"
          required
          hint="A serving endpoint of an external chat model with tool calling. Callers of the agent need CAN_QUERY on it."
          error={shown.chatEndpoint}
        >
          <Select
            id="agent-chat-endpoint"
            aria-label="Chat endpoint"
            value={draft.chatEndpoint}
            placeholder={chatOptions.length === 0 ? "No external chat endpoint" : "Pick an endpoint"}
            onValueChange={(value) => set({ chatEndpoint: value })}
            options={chatOptions}
          />
        </Field>
        <Field id="agent-system-prompt" label="System prompt" optional hint={`Up to ${MAX_PROMPT} characters.`} error={shown.systemPrompt}>
          <Textarea id="agent-system-prompt" rows={6} value={draft.systemPrompt} placeholder="You answer questions about orders using the tools." onChange={(e) => set({ systemPrompt: e.target.value })} />
        </Field>
        <ToolsEditor tools={draft.tools} errors={shown.tools} countError={shown.toolCount} onChange={(tools) => set({ tools })} />
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <Field id="agent-max-steps" label="Max steps" hint="Most model turns of one run, 1 to 20." error={shown.maxSteps}>
            <Input id="agent-max-steps" inputMode="numeric" value={draft.maxSteps} aria-invalid={shown.maxSteps ? true : undefined} onChange={(e) => set({ maxSteps: e.target.value })} />
          </Field>
          <Field id="agent-temperature" label="Temperature" optional hint="0 to 2; empty keeps the endpoint's default." error={shown.temperature}>
            <Input id="agent-temperature" inputMode="decimal" value={draft.temperature} aria-invalid={shown.temperature ? true : undefined} onChange={(e) => set({ temperature: e.target.value })} />
          </Field>
        </div>
        <Field id="agent-warehouse" label="Warehouse" hint="Where function and SQL tools run, as the caller.">
          <Select id="agent-warehouse" aria-label="Warehouse" value={draft.warehouseId || ANY} onValueChange={(value) => set({ warehouseId: value === ANY ? "" : value })} options={warehouseOptions} />
        </Field>
        <Field id="agent-comment" label="Comment" optional>
          <Textarea id="agent-comment" rows={2} value={draft.comment} onChange={(e) => set({ comment: e.target.value })} />
        </Field>
        {create.error ? (
          <Refusal error={create.error} privilege="CREATE MODEL VERSION" securable={model} ask="Ask the model's owner or a catalog admin for it." />
        ) : null}
        <button type="submit" hidden />
      </form>
    </SlideOver>
  );
}
