"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import { askAssistant, type AssistantContext, type AssistantDone, type AssistantMode, type AssistantRequest } from "./assistant-client";

// One assistant conversation per SQL editor, kept only in this component's
// memory (business-spec ai.sql_assistant: conversations stay in the
// browser - never in storage, the query cache or the control plane). Chat
// requests carry the earlier turns; the other modes stand alone.

export type AssistantTurn = {
  id: number;
  role: "user" | "assistant";
  /** What the user sent, or the answer so far. */
  content: string;
  mode: AssistantMode;
  context?: AssistantContext;
  done?: AssistantDone;
  error?: unknown;
  streaming?: boolean;
  stopped?: boolean;
};

const MAX_HISTORY = 20;
const MAX_TURN = 16_000;

/** Earlier finished chat turns to send with a chat request. */
export function chatHistory(turns: readonly AssistantTurn[]): NonNullable<AssistantRequest["history"]> {
  return turns
    .filter((t) => !t.error && !t.streaming && t.content.trim() !== "")
    .slice(-MAX_HISTORY)
    .map((t) => ({ role: t.role, content: t.content.slice(0, MAX_TURN) }));
}

export function useAssistant(workspace: string) {
  const [turns, setTurns] = useState<AssistantTurn[]>([]);
  const nextId = useRef(0);
  const abort = useRef<AbortController | null>(null);
  const streaming = turns.some((t) => t.streaming);
  useEffect(() => () => abort.current?.abort(), []);

  const patch = (id: number, change: (turn: AssistantTurn) => Partial<AssistantTurn>) =>
    setTurns((all) => all.map((t) => (t.id === id ? { ...t, ...change(t) } : t)));

  /** Sends `request`, shown in the conversation as `label`. */
  const ask = useCallback(
    async (label: string, request: AssistantRequest) => {
      abort.current?.abort();
      const user: AssistantTurn = { id: nextId.current++, role: "user", content: label, mode: request.mode };
      const answer: AssistantTurn = { id: nextId.current++, role: "assistant", content: "", mode: request.mode, streaming: true };
      const body = request.mode === "chat" ? { ...request, history: chatHistory(turns) } : request;
      setTurns((all) => [...all, user, answer]);
      const controller = new AbortController();
      abort.current = controller;
      try {
        await askAssistant(
          workspace,
          body,
          (event) => {
            if (event.type === "context") patch(answer.id, () => ({ context: event.data }));
            else if (event.type === "delta") patch(answer.id, (t) => ({ content: t.content + event.data.text }));
            else if (event.type === "done") patch(answer.id, () => ({ done: event.data }));
          },
          controller.signal,
        );
        patch(answer.id, () => ({ streaming: false }));
      } catch (error) {
        patch(answer.id, () => (controller.signal.aborted ? { streaming: false, stopped: true } : { streaming: false, error }));
      } finally {
        if (abort.current === controller) abort.current = null;
      }
    },
    [turns, workspace],
  );

  const stop = useCallback(() => abort.current?.abort(), []);

  const clear = useCallback(() => {
    abort.current?.abort();
    setTurns([]);
  }, []);

  return { turns, streaming, ask, stop, clear };
}
