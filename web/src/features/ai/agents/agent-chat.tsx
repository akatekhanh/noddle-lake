"use client";

import { Eraser, GitBranch, Send, Square } from "lucide-react";
import Link from "next/link";
import { useState, type ReactNode } from "react";
import { Button, Textarea } from "@/components/kit";
import { GatedButton } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { servingHref } from "../serving/serving-page";
import { traceDrawer } from "../serving/traces-tab";
import { Refusal } from "./refusal";
import { RunSteps } from "./run-steps";
import { useAgentChat, type AgentTurn } from "./use-agent-chat";

type Props = {
  endpoint: string;
  /** Whether the caller holds CAN_QUERY on the endpoint. */
  canQuery: boolean;
  /** Actions under a finished answer (the review app's rating). */
  answerActions?: (turn: AgentTurn) => ReactNode;
};

export const QUERY_REASON = "Needs CAN_QUERY on this endpoint.";

/** The endpoint's Traces tab with one trace open. */
export function traceHref(root: string, endpoint: string, traceId: string): string {
  return `${servingHref(root, endpoint, "traces")}&drawer=${encodeURIComponent(traceDrawer(traceId))}`;
}

/**
 * A test chat with an agent endpoint through the AI gateway as the
 * signed-in user: each answer shows the run's model turns and tool calls as
 * they stream in, then the answer and the run's trace id (linking to the
 * endpoint's Traces tab). Nothing is stored but the endpoint's own traces.
 */
export function AgentChat({ endpoint, canQuery, answerActions }: Props) {
  const { workspace, root } = useWorkspaceRoute();
  const chat = useAgentChat(workspace.name);
  const [draft, setDraft] = useState("");
  const canSend = canQuery && draft.trim() !== "" && !chat.streaming;

  const send = () => {
    if (!canSend) return;
    void chat.send(draft.trim(), endpoint);
    setDraft("");
  };

  return (
    <div className="flex flex-col gap-3">
      <div className="flex justify-end">
        <Button size="sm" icon={Eraser} onClick={chat.clear} disabled={chat.turns.length === 0}>
          Clear
        </Button>
      </div>
      {chat.turns.length === 0 ? (
        <p className="py-6 text-center text-xs text-muted">No messages yet. Ask something the agent&apos;s tools can answer.</p>
      ) : (
        <ol aria-label="Conversation" aria-live="polite" className="flex max-h-[36rem] flex-col gap-3 overflow-y-auto">
          {chat.turns.map((turn) => (
            <li key={turn.id} aria-label={turn.role === "user" ? "You" : "Agent"} className={turn.role === "user" ? "self-end sm:max-w-[80%]" : "flex flex-col gap-2 sm:max-w-[95%]"}>
              {turn.role === "user" ? (
                <div className="rounded-lg bg-ink px-3 py-2 text-[13px] whitespace-pre-wrap text-surface">{turn.content}</div>
              ) : (
                <AnswerTurn endpoint={endpoint} turn={turn} traceLink={turn.traceId ? traceHref(root, endpoint, turn.traceId) : null} actions={answerActions} />
              )}
            </li>
          ))}
        </ol>
      )}
      <form
        className="flex flex-col gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          send();
        }}
      >
        <label htmlFor={`agent-message-${endpoint}`} className="sr-only">
          Message
        </label>
        <Textarea
          id={`agent-message-${endpoint}`}
          rows={3}
          value={draft}
          disabled={!canQuery}
          placeholder={canQuery ? "Type a message. Enter sends, Shift+Enter adds a line." : QUERY_REASON}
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
          <GatedButton allowed={canQuery} reason={QUERY_REASON} type="submit" variant="primary" icon={Send} disabled={!canSend}>
            Send
          </GatedButton>
        </div>
      </form>
    </div>
  );
}

function AnswerTurn({ endpoint, turn, traceLink, actions }: { endpoint: string; turn: AgentTurn; traceLink: string | null; actions?: (turn: AgentTurn) => ReactNode }) {
  const finished = !turn.streaming && !turn.error && !turn.stopped;
  return (
    <>
      <RunSteps steps={turn.steps} running={turn.streaming} />
      {turn.content ? <div className="rounded-lg border border-border bg-subtle px-3 py-2 text-[13px] whitespace-pre-wrap text-foreground">{turn.content}</div> : null}
      {finished && !turn.content ? <p className="text-xs text-muted">The run ended without an answer.</p> : null}
      {turn.finishReason === "max_steps" ? <p className="text-xs text-muted">Stopped at the agent&apos;s step limit before a final answer.</p> : null}
      {turn.stopped ? <p className="text-[11px] text-muted">Stopped.</p> : null}
      {turn.error ? (
        <Refusal
          error={turn.error}
          privilege="CAN_QUERY"
          securable={endpoint}
          ask="A run needs CAN_QUERY on the agent endpoint and on its chat endpoint. Ask the endpoint's creator or a workspace admin."
        />
      ) : null}
      {finished ? (
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-muted">
          {turn.traceId && traceLink ? (
            <Link href={traceLink} className="inline-flex items-center gap-1 hover:text-foreground hover:underline" aria-label={`Trace ${turn.traceId}`}>
              <GitBranch aria-hidden className="size-3" />
              <span className="font-mono">{turn.traceId}</span>
            </Link>
          ) : (
            <span>No trace id (the endpoint records traces only with an inference table).</span>
          )}
          {actions ? actions(turn) : null}
        </div>
      ) : null}
    </>
  );
}
