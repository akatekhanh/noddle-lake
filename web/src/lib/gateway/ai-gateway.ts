import { ApiError } from "@/lib/api/errors";
import { dataTokenFor, forgetDataToken } from "./data-token";
import { parseSseChunk, type ChatChunk } from "./sse";

// The AI gateway (architecture component ai_gateway, ADR-026): an
// OpenAI-compatible gateway in the workspace's data plane. The browser calls
// it directly with a data token, like the query gateway, so prompts,
// completions and index rows never pass through the control plane
// (business-spec ai.ai_gateway, AC-AI-03).
//
// Base URL: the ai_gateway_url the metastore returns with each data token
// (the workspace's data plane, null without the ai product), otherwise
// NEXT_PUBLIC_LAKE_AI_GATEWAY_URL, otherwise the local dev default.
export const DEFAULT_AI_GATEWAY_URL = "http://localhost:8487";

export function aiGatewayBaseUrl(fromToken?: string | null): string {
  const base = fromToken || process.env.NEXT_PUBLIC_LAKE_AI_GATEWAY_URL || DEFAULT_AI_GATEWAY_URL;
  return base.replace(/\/+$/, "");
}

/** The OpenAI-compatible base URL SDKs point at (model = serving endpoint name). */
export function openAiBaseUrl(gatewayBase: string = aiGatewayBaseUrl()): string {
  return `${gatewayBase}/api/1.0/ai/v1`;
}

/** The AI gateway base URL of `workspace`'s data plane, from its data token. */
export async function resolveAiGatewayUrl(workspace: string): Promise<string> {
  return aiGatewayBaseUrl((await dataTokenFor(workspace)).ai_gateway_url);
}

/** The AI gateway could not be reached at all (down, wrong URL, or CORS refused). */
export class AiGatewayUnreachableError extends Error {
  readonly title = "AI gateway unreachable";
  constructor(url: string) {
    super(`No answer from ${url}. Check that the AI gateway runs in this workspace's data plane and allows this console's origin.`);
    this.name = "AiGatewayUnreachableError";
  }
}

type Post = { path: string; body: unknown; signal?: AbortSignal };

async function send(workspace: string, { path, body, signal }: Post): Promise<Response> {
  const token = await dataTokenFor(workspace);
  const base = aiGatewayBaseUrl(token.ai_gateway_url);
  try {
    return await fetch(`${base}/api/1.0/ai${path}`, {
      method: "POST",
      headers: { authorization: `Bearer ${token.token}`, "content-type": "application/json" },
      body: JSON.stringify(body),
      signal,
    });
  } catch (error) {
    if (signal?.aborted) throw error;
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

/** POSTs to the gateway; a 401 (expired or refused data token) mints a new token and retries once. */
async function post(workspace: string, request: Post): Promise<Response> {
  let response = await send(workspace, request);
  if (response.status === 401) {
    forgetDataToken(workspace);
    response = await send(workspace, request);
  }
  if (!response.ok) throw new ApiError(response.status, await readJson(response));
  return response;
}

async function postJson<T>(workspace: string, path: string, body: unknown): Promise<T> {
  return (await readJson(await post(workspace, { path, body }))) as T;
}

// Operations -----------------------------------------------------------------

/** queryServingEndpoint: any OpenAI-style body (messages, prompt or input) or dataframe_records. */
export function queryServingEndpoint(workspace: string, name: string, body: Record<string, unknown>): Promise<Record<string, unknown>> {
  return postJson(workspace, `/serving-endpoints/${encodeURIComponent(name)}/invocations`, body);
}

export type ChatMessage = { role: "system" | "user" | "assistant"; content: string };
export type ChatRequest = { model: string; messages: ChatMessage[]; temperature?: number; max_tokens?: number };
export type Usage = { prompt_tokens?: number; completion_tokens?: number; total_tokens?: number };

/**
 * createChatCompletion with stream: true. Calls onDelta for each piece of
 * the answer as it arrives and resolves with the usage the last chunk
 * carried, if any. Abort with `signal` to stop the stream.
 */
export async function streamChatCompletion(
  workspace: string,
  request: ChatRequest,
  onDelta: (text: string) => void,
  signal?: AbortSignal,
): Promise<Usage | null> {
  const response = await post(workspace, { path: "/v1/chat/completions", body: { ...request, stream: true }, signal });
  const isStream = response.headers.get("content-type")?.includes("text/event-stream");
  if (!isStream || !response.body) {
    // A gateway that answers without streaming: one whole completion.
    const whole = (await readJson(response)) as { choices?: { message?: { content?: string } }[]; usage?: Usage } | undefined;
    const text = whole?.choices?.[0]?.message?.content ?? "";
    if (text) onDelta(text);
    return whole?.usage ?? null;
  }
  const reader = response.body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  let usage: Usage | null = null;
  const handle = (chunk: ChatChunk) => {
    const delta = chunk.choices?.[0]?.delta?.content;
    if (delta) onDelta(delta);
    if (chunk.usage) usage = chunk.usage;
  };
  for (;;) {
    const { value, done } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true });
    const { events, rest, finished } = parseSseChunk(buffer);
    buffer = rest;
    events.forEach(handle);
    if (finished) {
      await reader.cancel().catch(() => undefined);
      break;
    }
  }
  if (buffer.trim()) parseSseChunk(`${buffer}\n\n`).events.forEach(handle);
  return usage;
}

export type VectorQuery = { query_text?: string; query_vector?: number[]; columns?: string[]; num_results: number };
export type VectorQueryResult = { columns: string[]; rows: unknown[][] };

/** queryVectorIndex: nearest rows with scores; needs SELECT on the index. */
export async function queryVectorIndex(workspace: string, name: string, query: VectorQuery): Promise<VectorQueryResult> {
  const data = await postJson<Partial<VectorQueryResult>>(workspace, `/vector-search/indexes/${encodeURIComponent(name)}/query`, query);
  return { columns: data?.columns ?? [], rows: data?.rows ?? [] };
}
