import { ApiError } from "@/lib/api/errors";
import { AiGatewayUnreachableError, aiGatewayBaseUrl } from "@/lib/gateway/ai-gateway";
import { dataTokenFor, forgetDataToken } from "@/lib/gateway/data-token";

// askSqlAssistant (openapi, business-spec ai.sql_assistant): the browser
// calls the AI gateway of the workspace's data plane with a data token, so
// the prompt, the answer and the conversation never pass through the
// control plane. The gateway grounds the prompt in the metadata the caller
// may browse, calls the workspace's chat default endpoint as the caller and
// streams Server-Sent Events back: one `context`, `delta` pieces, then
// `done` (or `error`). It never runs SQL; the editor runs what the user
// chooses to run.

export type AssistantMode = "chat" | "generate" | "explain" | "fix" | "optimize" | "complete";

export type AssistantRequest = {
  mode: AssistantMode;
  sql?: string;
  error_message?: string;
  cursor?: number;
  question?: string;
  context?: { catalog?: string; schema?: string; tables?: string[] };
  endpoint?: string;
  history?: { role: "user" | "assistant"; content: string }[];
};

export type AssistantContext = { endpoint: string; grounded: string[]; grounding: "ok" | "partial" | "unavailable" };
export type AssistantDone = { sql: string | null; explanation: string | null; tables_used: string[] };

export type AssistantEvent =
  | { type: "context"; data: AssistantContext }
  | { type: "delta"; data: { text: string } }
  | { type: "done"; data: AssistantDone }
  | { type: "error"; data: { error_code: string; message: string } };

const TYPES = new Set(["context", "delta", "done", "error"]);

/** Every complete named event in `buffer`; the incomplete tail comes back as `rest`. */
export function parseAssistantEvents(buffer: string): { events: AssistantEvent[]; rest: string } {
  const blocks = buffer.replace(/\r\n/g, "\n").split("\n\n");
  const rest = blocks.pop() ?? "";
  const events: AssistantEvent[] = [];
  for (const block of blocks) {
    let type = "message";
    const data: string[] = [];
    for (const line of block.split("\n")) {
      if (line.startsWith("event:")) type = line.slice(6).trim();
      else if (line.startsWith("data:")) data.push(line.slice(5).replace(/^ /, ""));
    }
    if (!TYPES.has(type) || data.length === 0) continue;
    try {
      events.push({ type, data: JSON.parse(data.join("\n")) } as AssistantEvent);
    } catch {
      // A malformed event is skipped; the stream goes on.
    }
  }
  return { events, rest };
}

async function send(workspace: string, body: AssistantRequest, signal?: AbortSignal): Promise<Response> {
  const token = await dataTokenFor(workspace);
  const base = aiGatewayBaseUrl(token.ai_gateway_url);
  try {
    return await fetch(`${base}/api/1.0/ai/assistant/chat`, {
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

/** The stream ended with an error event (the gateway's words, as an ApiError). */
function streamError(data: { error_code: string; message: string }): ApiError {
  return new ApiError(503, data);
}

/**
 * Asks the assistant and calls `onEvent` for each event as it arrives.
 * Refusals before the answer (no CAN_QUERY, no chat default, a rate limit)
 * throw ApiError; an error event mid-answer throws too, after the events
 * before it. A 401 mints a new data token and retries once.
 */
export async function askAssistant(workspace: string, body: AssistantRequest, onEvent: (event: AssistantEvent) => void, signal?: AbortSignal): Promise<void> {
  let response = await send(workspace, body, signal);
  if (response.status === 401) {
    forgetDataToken(workspace);
    response = await send(workspace, body, signal);
  }
  if (!response.ok) throw new ApiError(response.status, await readJson(response));
  if (!response.body) throw new ApiError(502, { error_code: "TEMPORARILY_UNAVAILABLE", message: "The assistant answered without a stream." });
  const reader = response.body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  const handle = (events: AssistantEvent[]) => {
    for (const event of events) {
      if (event.type === "error") throw streamError(event.data);
      onEvent(event);
    }
  };
  for (;;) {
    const { value, done } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true });
    const parsed = parseAssistantEvents(buffer);
    buffer = parsed.rest;
    handle(parsed.events);
  }
  if (buffer.trim()) handle(parseAssistantEvents(`${buffer}\n\n`).events);
}
