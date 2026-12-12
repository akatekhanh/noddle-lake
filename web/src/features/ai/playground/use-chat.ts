"use client";

import { useCallback, useRef, useState } from "react";
import { streamChatCompletion, type ChatMessage, type Usage } from "@/lib/gateway/ai-gateway";

// One playground conversation, kept only in this component's memory
// (business-spec ai.playground: conversations stay in the browser - never in
// storage, the query cache or any server but the AI gateway that answers).

export type Turn = {
  id: number;
  role: "user" | "assistant";
  content: string;
  usage?: Usage | null;
  error?: unknown;
  streaming?: boolean;
  /** Stopped by the user before the answer finished. */
  stopped?: boolean;
};

export type ChatSettings = { endpoint: string; systemPrompt: string; temperature: number; maxTokens: number };

/** Messages to send: the system prompt, then every finished turn (failed answers left out). */
export function requestMessages(systemPrompt: string, turns: Turn[]): ChatMessage[] {
  const history = turns.filter((t) => !t.error && !(t.role === "assistant" && t.content === "")).map((t) => ({ role: t.role, content: t.content }));
  return systemPrompt.trim() ? [{ role: "system", content: systemPrompt.trim() }, ...history] : history;
}

export function useChat(workspace: string) {
  const [turns, setTurns] = useState<Turn[]>([]);
  const nextId = useRef(0);
  const abort = useRef<AbortController | null>(null);
  const streaming = turns.some((t) => t.streaming);

  const patchTurn = (id: number, patch: (turn: Turn) => Partial<Turn>) => setTurns((all) => all.map((t) => (t.id === id ? { ...t, ...patch(t) } : t)));

  const send = useCallback(
    async (text: string, settings: ChatSettings) => {
      const user: Turn = { id: nextId.current++, role: "user", content: text };
      const answer: Turn = { id: nextId.current++, role: "assistant", content: "", streaming: true };
      const messages = requestMessages(settings.systemPrompt, [...turns, user]);
      setTurns((all) => [...all, user, answer]);
      const controller = new AbortController();
      abort.current = controller;
      try {
        const usage = await streamChatCompletion(
          workspace,
          { model: settings.endpoint, messages, temperature: settings.temperature, max_tokens: settings.maxTokens },
          (delta) => patchTurn(answer.id, (t) => ({ content: t.content + delta })),
          controller.signal,
        );
        patchTurn(answer.id, () => ({ streaming: false, usage }));
      } catch (error) {
        patchTurn(answer.id, () => (controller.signal.aborted ? { streaming: false, stopped: true } : { streaming: false, error }));
      } finally {
        abort.current = null;
      }
    },
    [turns, workspace],
  );

  const stop = useCallback(() => abort.current?.abort(), []);

  const clear = useCallback(() => {
    abort.current?.abort();
    setTurns([]);
  }, []);

  return { turns, streaming, send, stop, clear };
}
