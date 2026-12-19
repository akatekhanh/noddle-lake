import { ApiError } from "@/lib/api/errors";
import { AiGatewayUnreachableError, aiGatewayBaseUrl } from "@/lib/gateway/ai-gateway";
import { dataTokenFor, forgetDataToken } from "@/lib/gateway/data-token";
import type { QaBenchmarkAnswer, QaConversation, QaFeedbackItem, QaFeedbackRequest, QaMessage } from "./api";
import { parseQaEvents, type QaEvent } from "./events";

// Conversations of Q&A spaces (openapi x-served-by ai_gateway): the browser
// calls the AI gateway of the workspace's data plane with a data token, so
// questions, answers and feedback never pass through the control plane
// (data_paths.qa_space_answer). A 401 is about the data token, never the
// console session: mint a new one and retry once.

type Init = { method?: "GET" | "POST"; body?: unknown; signal?: AbortSignal };

async function send(workspace: string, path: string, init: Init): Promise<Response> {
  const token = await dataTokenFor(workspace);
  const base = aiGatewayBaseUrl(token.ai_gateway_url);
  const headers: Record<string, string> = { authorization: `Bearer ${token.token}` };
  if (init.body !== undefined) headers["content-type"] = "application/json";
  try {
    return await fetch(`${base}/api/1.0/ai${path}`, {
      method: init.method ?? "GET",
      headers,
      body: init.body === undefined ? undefined : JSON.stringify(init.body),
      signal: init.signal,
    });
  } catch (error) {
    if (init.signal?.aborted) throw error;
    throw new AiGatewayUnreachableError(base);
  }
}

async function readJson(response: Response): Promise<unknown> {
  try {
    return await response.json();
  } catch {
    return undefined;
  }
}

async function call(workspace: string, path: string, init: Init = {}): Promise<Response> {
  let response = await send(workspace, path, init);
  if (response.status === 401) {
    forgetDataToken(workspace);
    response = await send(workspace, path, init);
  }
  if (!response.ok) throw new ApiError(response.status, await readJson(response));
  return response;
}

async function json<T>(workspace: string, path: string, init: Init = {}): Promise<T> {
  return (await readJson(await call(workspace, path, init))) as T;
}

const space = (id: string) => `/qa-spaces/${encodeURIComponent(id)}`;
const conversation = (spaceId: string, id: string) => `${space(spaceId)}/conversations/${encodeURIComponent(id)}`;

export function createQaConversation(workspace: string, spaceId: string, title?: string): Promise<QaConversation> {
  return json(workspace, `${space(spaceId)}/conversations`, { method: "POST", body: title ? { title: title.slice(0, 200) } : {} });
}

export async function listQaConversations(workspace: string, spaceId: string): Promise<QaConversation[]> {
  return (await json<{ conversations?: QaConversation[] }>(workspace, `${space(spaceId)}/conversations`)).conversations ?? [];
}

export function getQaConversation(workspace: string, spaceId: string, id: string): Promise<QaConversation> {
  return json(workspace, conversation(spaceId, id));
}

export function rateQaMessage(workspace: string, spaceId: string, conversationId: string, messageId: string, body: QaFeedbackRequest): Promise<QaMessage> {
  return json(workspace, `${conversation(spaceId, conversationId)}/messages/${encodeURIComponent(messageId)}/feedback`, { method: "POST", body });
}

export async function listQaFeedback(workspace: string, spaceId: string): Promise<QaFeedbackItem[]> {
  return (await json<{ feedback?: QaFeedbackItem[] }>(workspace, `${space(spaceId)}/feedback`)).feedback ?? [];
}

export async function runQaBenchmarks(workspace: string, spaceId: string): Promise<QaBenchmarkAnswer[]> {
  return (await json<{ results?: QaBenchmarkAnswer[] }>(workspace, `${space(spaceId)}/benchmarks/run`, { method: "POST", body: {} })).results ?? [];
}

/**
 * askQaSpace: posts the question and calls `onEvent` for each event as it
 * arrives, error events included (the answer shows them). Refusals before
 * the answer starts (no CAN_RUN, no endpoint or CAN_QUERY, a rate limit)
 * throw ApiError. Abort with `signal` to stop the stream.
 */
export async function askQaSpace(
  workspace: string,
  spaceId: string,
  conversationId: string,
  content: string,
  onEvent: (event: QaEvent) => void,
  signal?: AbortSignal,
): Promise<void> {
  const response = await call(workspace, `${conversation(spaceId, conversationId)}/messages`, { method: "POST", body: { content }, signal });
  if (!response.body) throw new ApiError(502, { error_code: "TEMPORARILY_UNAVAILABLE", message: "The space answered without a stream." });
  const reader = response.body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  for (;;) {
    const { value, done } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true });
    const parsed = parseQaEvents(buffer);
    buffer = parsed.rest;
    parsed.events.forEach(onEvent);
  }
  if (buffer.trim()) parseQaEvents(`${buffer}\n\n`).events.forEach(onEvent);
}
