"use client";

import { Eraser, MessageSquareText, Send, Square } from "lucide-react";
import { useState } from "react";
import { Button, Card, EmptyState, ErrorBanner, Field, Input, PageBody, PageHeader, Select, Skeleton, Textarea } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { ServingEndpoint } from "@/lib/api/endpoints/ai";
import { formatCount } from "@/lib/format";
import { useServingEndpoints } from "../queries";
import { endpointTasks, reaches } from "../serving/model";
import { useChat, type Turn } from "./use-chat";

/** Endpoints the caller may chat with: CAN_QUERY and a chat task. */
export function chatEndpoints(endpoints: ServingEndpoint[] | undefined): ServingEndpoint[] {
  return (endpoints ?? []).filter((e) => reaches(e.caller_level, "CAN_QUERY") && endpointTasks(e).includes("chat"));
}

export type SettingsErrors = { temperature?: string; maxTokens?: string };

export function validateSettings(temperature: string, maxTokens: string): SettingsErrors {
  const errors: SettingsErrors = {};
  const t = Number(temperature);
  if (temperature.trim() === "" || !Number.isFinite(t) || t < 0 || t > 2) errors.temperature = "From 0 to 2.";
  if (!/^\d+$/.test(maxTokens.trim()) || Number(maxTokens) < 1 || Number(maxTokens) > 32_768) errors.maxTokens = "A whole number from 1 to 32768.";
  return errors;
}

/**
 * /w/<workspace>/playground: chat with a serving endpoint through the AI
 * gateway as the signed-in user, answers streamed (SSE). The conversation
 * lives only in this page's memory: leaving or clearing drops it.
 */
export function PlaygroundPage() {
  const { workspace } = useWorkspaceRoute();
  const endpoints = useServingEndpoints();
  const usable = chatEndpoints(endpoints.data);
  const [picked, setPicked] = useState("");
  const [systemPrompt, setSystemPrompt] = useState("");
  const [temperature, setTemperature] = useState("0.7");
  const [maxTokens, setMaxTokens] = useState("512");
  const [draft, setDraft] = useState("");
  const chat = useChat(workspace.name);
  const endpoint = usable.find((e) => e.name === picked)?.name ?? usable[0]?.name ?? "";
  const errors = validateSettings(temperature, maxTokens);
  const canSend = endpoint !== "" && draft.trim() !== "" && !chat.streaming && Object.keys(errors).length === 0;

  const send = () => {
    if (!canSend) return;
    void chat.send(draft.trim(), { endpoint, systemPrompt, temperature: Number(temperature), maxTokens: Number(maxTokens) });
    setDraft("");
  };

  return (
    <PageBody>
      <PageHeader
        title="Playground"
        icon={MessageSquareText}
        description="Try prompts against a serving endpoint you can query. Calls go through the AI gateway as you; the conversation stays in this browser tab and is never saved."
      />
      {endpoints.error ? <ErrorBanner error={endpoints.error} onRetry={() => void endpoints.refetch()} /> : null}
      {endpoints.isPending ? (
        <Skeleton className="h-40 w-full" />
      ) : usable.length === 0 ? (
        <Card>
          <EmptyState kind="no-data" title="No endpoint to chat with" description="The playground needs a serving endpoint with a chat task that you hold CAN_QUERY on." />
        </Card>
      ) : (
        <div className="grid gap-4 lg:grid-cols-[18rem_1fr]">
          <Card title="Settings">
            <div className="flex flex-col gap-3">
              <Field id="pg-endpoint" label="Endpoint">
                <Select id="pg-endpoint" aria-label="Endpoint" value={endpoint} onValueChange={setPicked} options={usable.map((e) => ({ value: e.name, label: e.name }))} />
              </Field>
              <Field id="pg-system" label="System prompt">
                <Textarea id="pg-system" rows={5} value={systemPrompt} placeholder="You answer briefly." onChange={(e) => setSystemPrompt(e.target.value)} />
              </Field>
              <div className="grid grid-cols-2 gap-3">
                <Field id="pg-temperature" label="Temperature" error={errors.temperature}>
                  <Input id="pg-temperature" inputMode="decimal" value={temperature} aria-invalid={errors.temperature ? true : undefined} onChange={(e) => setTemperature(e.target.value)} />
                </Field>
                <Field id="pg-max-tokens" label="Max tokens" error={errors.maxTokens}>
                  <Input id="pg-max-tokens" inputMode="numeric" value={maxTokens} aria-invalid={errors.maxTokens ? true : undefined} onChange={(e) => setMaxTokens(e.target.value)} />
                </Field>
              </div>
            </div>
          </Card>
          <Card
            title="Conversation"
            actions={
              <Button size="sm" icon={Eraser} onClick={chat.clear} disabled={chat.turns.length === 0}>
                Clear
              </Button>
            }
          >
            <div className="flex flex-col gap-3">
              <Transcript turns={chat.turns} />
              <form
                className="flex flex-col gap-2"
                onSubmit={(event) => {
                  event.preventDefault();
                  send();
                }}
              >
                <label htmlFor="pg-message" className="sr-only">
                  Message
                </label>
                <Textarea
                  id="pg-message"
                  rows={3}
                  value={draft}
                  placeholder="Type a message. Enter sends, Shift+Enter adds a line."
                  onChange={(e) => setDraft(e.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === "Enter" && !event.shiftKey) {
                      event.preventDefault();
                      send();
                    }
                  }}
                />
                <div className="flex justify-end gap-2">
                  {chat.streaming ? (
                    <Button icon={Square} onClick={chat.stop}>
                      Stop
                    </Button>
                  ) : null}
                  <Button type="submit" variant="primary" icon={Send} disabled={!canSend}>
                    Send
                  </Button>
                </div>
              </form>
            </div>
          </Card>
        </div>
      )}
    </PageBody>
  );
}

function Transcript({ turns }: { turns: Turn[] }) {
  if (turns.length === 0) return <p className="py-6 text-center text-xs text-muted">No messages yet.</p>;
  return (
    <ol aria-label="Conversation" aria-live="polite" className="flex max-h-[28rem] flex-col gap-3 overflow-y-auto">
      {turns.map((turn) => (
        <li key={turn.id} aria-label={turn.role === "user" ? "You" : "Assistant"} className={turn.role === "user" ? "self-end sm:max-w-[80%]" : "sm:max-w-[90%]"}>
          {/* A failed or stopped answer with no text gets no empty bubble. */}
          {turn.content || turn.streaming ? (
            <div className={turn.role === "user" ? "rounded-lg bg-ink px-3 py-2 text-[13px] whitespace-pre-wrap text-surface" : "rounded-lg border border-border bg-subtle px-3 py-2 text-[13px] whitespace-pre-wrap text-foreground"}>
              {turn.content || <span className="text-muted">...</span>}
            </div>
          ) : null}
          {turn.stopped ? <p className="mt-0.5 text-[11px] text-muted">Stopped.</p> : null}
          {turn.error ? (
            <div className="mt-1">
              <ErrorBanner error={turn.error} />
            </div>
          ) : null}
          {turn.role === "assistant" && turn.usage ? (
            <p className="mt-0.5 text-[11px] text-muted tabular-nums">
              {formatCount(turn.usage.prompt_tokens ?? 0)} tokens in, {formatCount(turn.usage.completion_tokens ?? 0)} out
            </p>
          ) : null}
        </li>
      ))}
    </ol>
  );
}
