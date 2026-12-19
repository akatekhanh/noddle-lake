"use client";

import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useRef, useState } from "react";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { QaFeedback } from "../api";
import { endAnswer, reduceAnswer, startAnswer, type Answer } from "../events";
import { askQaSpace, createQaConversation } from "../gateway";
import { qaKeys } from "../queries";

// The answers asked in this view, per conversation, while they stream and
// after: a question creates the conversation first when none is open, then
// askQaSpace streams the answer. A refusal before the answer starts (the
// gateway's JSON error) is kept apart and shown as a cue. Stored answers
// come from getQaConversation; this hook only adds what was asked here.

export type QaChat = {
  /** Answers asked here in `conversationId` (newest last). */
  live: Answer[];
  asking: boolean;
  refusal: unknown;
  ask: (question: string) => Promise<void>;
  stop: () => void;
  dismissRefusal: () => void;
  setFeedback: (messageId: string, feedback: QaFeedback | null) => void;
};

export function useQaChat(spaceId: string, conversationId: string | null, onConversation: (id: string) => void): QaChat {
  const { workspace } = useWorkspaceRoute();
  const client = useQueryClient();
  const [byConversation, setByConversation] = useState<Record<string, Answer[]>>({});
  const [asking, setAsking] = useState(false);
  const [refusal, setRefusal] = useState<unknown>(null);
  const abort = useRef<AbortController | null>(null);
  const nextKey = useRef(0);
  useEffect(() => () => abort.current?.abort(), []);

  const patch = (conversation: string, key: string, change: (a: Answer) => Answer) =>
    setByConversation((all) => ({ ...all, [conversation]: (all[conversation] ?? []).map((a) => (a.key === key ? change(a) : a)) }));

  const ask = useCallback(
    async (question: string) => {
      const text = question.trim();
      if (!text || asking) return;
      abort.current?.abort();
      const controller = new AbortController();
      abort.current = controller;
      setAsking(true);
      setRefusal(null);
      let conversation = conversationId;
      const key = `local-${nextKey.current++}`;
      const progress = { started: false };
      try {
        if (!conversation) {
          conversation = (await createQaConversation(workspace.name, spaceId, text)).id;
          onConversation(conversation);
        }
        const target = conversation;
        setByConversation((all) => ({ ...all, [target]: [...(all[target] ?? []), startAnswer(key, text)] }));
        await askQaSpace(workspace.name, spaceId, target, text, (event) => {
          progress.started = true;
          patch(target, key, (a) => reduceAnswer(a, event));
        }, controller.signal);
        patch(target, key, endAnswer);
      } catch (error) {
        const target = conversation;
        if (controller.signal.aborted) {
          if (target) patch(target, key, (a) => ({ ...a, streaming: false, state: null }));
        } else if (progress.started && target) {
          // The stream broke after the answer started: end that answer.
          patch(target, key, endAnswer);
        } else {
          // A refusal before the answer started: drop the empty answer, show the cue.
          if (target) setByConversation((all) => ({ ...all, [target]: (all[target] ?? []).filter((a) => a.key !== key) }));
          setRefusal(error);
        }
      } finally {
        if (abort.current === controller) abort.current = null;
        setAsking(false);
        void client.invalidateQueries({ queryKey: qaKeys.conversations(workspace.id, spaceId) });
        // The stored copy takes the new message; the live one wins while both exist (same message id).
        if (conversation) void client.invalidateQueries({ queryKey: qaKeys.conversation(workspace.id, spaceId, conversation) });
      }
    },
    [asking, client, conversationId, onConversation, spaceId, workspace.id, workspace.name],
  );

  const setFeedback = useCallback((messageId: string, feedback: QaFeedback | null) => {
    setByConversation((all) => Object.fromEntries(Object.entries(all).map(([c, list]) => [c, list.map((a) => (a.messageId === messageId ? { ...a, feedback } : a))])));
  }, []);

  return {
    live: conversationId ? (byConversation[conversationId] ?? []) : [],
    asking,
    refusal,
    ask,
    stop: () => abort.current?.abort(),
    dismissRefusal: () => setRefusal(null),
    setFeedback,
  };
}
