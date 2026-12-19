"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { getAiFunctionSettings } from "@/lib/api/endpoints/ai-functions";
import { listWarehouses } from "@/lib/api/endpoints/warehouse";
import type { QueryResult } from "@/lib/gateway/run-query";
import { createQaSpace, deleteQaSpace, getQaSpace, listQaSpaces, updateQaSpace, type QaConversation, type QaDefinition, type QaFeedbackRequest, type QaSpace } from "./api";
import { getQaConversation, listQaConversations, listQaFeedback, rateQaMessage } from "./gateway";
import { runQaSql, sqlRequest } from "./run-sql";
import type { QaParameter } from "./api";

// Query keys and hooks of the Q&A spaces area, per workspace. Definitions
// come from the metastore; conversations and feedback from the AI gateway;
// answer rows from the query gateway, cached in memory only.
export const qaKeys = {
  all: (ws: string) => ["qa-spaces", ws] as const,
  list: (ws: string) => ["qa-spaces", ws, "list"] as const,
  detail: (ws: string, id: string) => ["qa-spaces", ws, "space", id] as const,
  conversations: (ws: string, id: string) => ["qa-spaces", ws, "space", id, "conversations"] as const,
  conversation: (ws: string, id: string, c: string) => ["qa-spaces", ws, "space", id, "conversation", c] as const,
  feedback: (ws: string, id: string) => ["qa-spaces", ws, "space", id, "feedback"] as const,
  result: (ws: string, key: string) => ["qa-spaces", ws, "result", key] as const,
  warehouses: (ws: string) => ["qa-spaces", ws, "warehouses"] as const,
  chatDefault: (ws: string) => ["qa-spaces", ws, "chat-default"] as const,
};

function useWs() {
  return useWorkspaceRoute().workspace;
}

export function useQaSpaces() {
  const ws = useWs();
  return useQuery({ queryKey: qaKeys.list(ws.id), queryFn: listQaSpaces });
}

export function useQaSpace(id: string) {
  const ws = useWs();
  return useQuery({ queryKey: qaKeys.detail(ws.id, id), queryFn: () => getQaSpace(id), enabled: id !== "" });
}

function useStore() {
  const ws = useWs();
  const client = useQueryClient();
  return (saved: QaSpace) => {
    client.setQueryData(qaKeys.detail(ws.id, saved.id), saved);
    void client.invalidateQueries({ queryKey: qaKeys.list(ws.id) });
  };
}

export function useCreateQaSpace() {
  const store = useStore();
  return useMutation({ mutationFn: (body: QaDefinition) => createQaSpace(body), onSuccess: store });
}

export function useUpdateQaSpace(id: string) {
  const store = useStore();
  return useMutation({ mutationFn: (body: QaDefinition) => updateQaSpace(id, body), onSuccess: store });
}

export function useDeleteQaSpace() {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => deleteQaSpace(id),
    onSuccess: (_, id) => {
      client.removeQueries({ queryKey: qaKeys.detail(ws.id, id) });
      void client.invalidateQueries({ queryKey: qaKeys.list(ws.id) });
    },
  });
}

/** SQL warehouses the caller holds CAN_USE on (listComputes kind sql_warehouse). */
export function useQaWarehouses(enabled = true) {
  const ws = useWs();
  return useQuery({ queryKey: qaKeys.warehouses(ws.id), queryFn: listWarehouses, enabled, staleTime: 60_000 });
}

/** The workspace's chat default endpoint (getAiFunctionSettings), or null. */
export function useChatDefault(enabled = true) {
  const ws = useWs();
  return useQuery({
    queryKey: qaKeys.chatDefault(ws.id),
    queryFn: async () => (await getAiFunctionSettings(ws.id)).chat_endpoint ?? null,
    enabled,
    staleTime: 5 * 60_000,
    retry: false,
  });
}

// AI gateway ------------------------------------------------------------------

export function useQaConversations(spaceId: string, enabled: boolean) {
  const { workspace } = useWorkspaceRoute();
  return useQuery({
    queryKey: qaKeys.conversations(workspace.id, spaceId),
    queryFn: () => listQaConversations(workspace.name, spaceId),
    enabled,
    retry: false,
  });
}

export function useQaConversation(spaceId: string, conversationId: string | null) {
  const { workspace } = useWorkspaceRoute();
  return useQuery({
    queryKey: qaKeys.conversation(workspace.id, spaceId, conversationId ?? ""),
    queryFn: () => getQaConversation(workspace.name, spaceId, conversationId!),
    enabled: Boolean(conversationId),
    retry: false,
  });
}

export function useQaFeedback(spaceId: string, enabled: boolean) {
  const { workspace } = useWorkspaceRoute();
  return useQuery({ queryKey: qaKeys.feedback(workspace.id, spaceId), queryFn: () => listQaFeedback(workspace.name, spaceId), enabled, retry: false });
}

export type RateInput = { conversationId: string; messageId: string; body: QaFeedbackRequest };

/** rateQaMessage; the loaded conversation takes the rated message. */
export function useRateQaMessage(spaceId: string) {
  const { workspace } = useWorkspaceRoute();
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ conversationId, messageId, body }: RateInput) => rateQaMessage(workspace.name, spaceId, conversationId, messageId, body),
    onSuccess: (message, { conversationId }) => {
      client.setQueryData<QaConversation>(qaKeys.conversation(workspace.id, spaceId, conversationId), (c) =>
        c ? { ...c, messages: (c.messages ?? []).map((m) => (m.id === message.id ? message : m)) } : c,
      );
      void client.invalidateQueries({ queryKey: qaKeys.feedback(workspace.id, spaceId) });
    },
  });
}

// Query gateway ---------------------------------------------------------------

export type ResultRequest = { sql: string | null; parameters: QaParameter[]; warehouseId: string | null; maxRows: number; enabled: boolean };

/** An answer's rows, run as the asker on the space's warehouse; cached 5 minutes in memory, never stored. */
export function useAnswerResult(r: ResultRequest) {
  const { workspace } = useWorkspaceRoute();
  const request = r.sql ? sqlRequest(r.sql, r.parameters) : null;
  const key = JSON.stringify([request, r.warehouseId, r.maxRows]);
  return useQuery<QueryResult>({
    queryKey: qaKeys.result(workspace.id, key),
    queryFn: ({ signal }) => runQaSql(workspace.name, r.warehouseId!, request!, r.maxRows, signal),
    enabled: r.enabled && request !== null && Boolean(r.warehouseId),
    staleTime: 5 * 60_000,
    retry: false,
  });
}
