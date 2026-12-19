"use client";

import { useCallback, useRef, useState } from "react";
import type { AgentRunStep } from "@/lib/api/endpoints/ai-agents";
import { runAgent } from "@/lib/gateway/ai-agents";
import type { ChatMessage } from "@/lib/gateway/ai-gateway";

// One test conversation with an agent endpoint, kept only in this
// component's memory like the playground's: each answer carries the run's
// steps (model turns and tool calls, as they streamed in) and its trace id.

export type AgentTurn = {
  id: number;
  role: "user" | "assistant";
  content: string;
  steps: AgentRunStep[];
  traceId?: string | null;
  finishReason?: string | null;
  /** The user's question this answer replies to (assistant turns). */
  question?: string;
  error?: unknown;
  streaming?: boolean;
  stopped?: boolean;
};

/** Messages to send: every finished turn, failed or empty answers left out. */
export function agentMessages(turns: readonly AgentTurn[]): ChatMessage[] {
  return turns.filter((t) => !t.error && !(t.role === "assistant" && t.content === "")).map((t) => ({ role: t.role, content: t.content }));
}

/** Adds a streamed step, replacing one with the same index (a step reported twice). */
export function mergeStep(steps: readonly AgentRunStep[], step: AgentRunStep): AgentRunStep[] {
  const rest = steps.filter((s) => s.index !== step.index);
  return [...rest, step].sort((a, b) => a.index - b.index);
}

export function useAgentChat(workspace: string) {
  const [turns, setTurns] = useState<AgentTurn[]>([]);
  const nextId = useRef(0);
  const abort = useRef<AbortController | null>(null);
  const streaming = turns.some((t) => t.streaming);

  const patchTurn = (id: number, patch: (turn: AgentTurn) => Partial<AgentTurn>) => setTurns((all) => all.map((t) => (t.id === id ? { ...t, ...patch(t) } : t)));

  const send = useCallback(
    async (text: string, endpoint: string) => {
      const user: AgentTurn = { id: nextId.current++, role: "user", content: text, steps: [] };
      const answer: AgentTurn = { id: nextId.current++, role: "assistant", content: "", steps: [], question: text, streaming: true };
      const messages = agentMessages([...turns, user]);
      setTurns((all) => [...all, user, answer]);
      const controller = new AbortController();
      abort.current = controller;
      try {
        const run = await runAgent(workspace, { model: endpoint, messages }, (step) => patchTurn(answer.id, (t) => ({ steps: mergeStep(t.steps, step) })), controller.signal);
        patchTurn(answer.id, (t) => ({
          streaming: false,
          content: run.answer,
          steps: run.steps.length > 0 ? run.steps : t.steps,
          traceId: run.traceId,
          finishReason: run.finishReason,
        }));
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
