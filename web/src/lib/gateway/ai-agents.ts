import type { AgentRunStep, EvaluationExample, TraceAssessment } from "@/lib/api/endpoints/ai-agents";
import { contract } from "@/generated/contract";
import { ApiError } from "@/lib/api/errors";
import { AiGatewayUnreachableError, aiGatewayBaseUrl, type ChatMessage } from "./ai-gateway";
import { dataTokenFor, forgetDataToken } from "./data-token";

// Phase 17 (P17a) data-plane calls of the AI gateway, made from the browser
// with a data token like the playground and the traces tab: agent runs
// (createChatCompletion on an agent endpoint, streamed as step events),
// examples appended to an evaluation dataset's table, and review labels
// (assessments). Messages, rows and labels never pass the control plane.

type Request = { method: "GET" | "POST"; path: string; body?: unknown; signal?: AbortSignal };

async function send(workspace: string, { method, path, body, signal }: Request): Promise<Response> {
  const token = await dataTokenFor(workspace);
  const base = aiGatewayBaseUrl(token.ai_gateway_url);
  const headers: Record<string, string> = { authorization: `Bearer ${token.token}` };
  if (body !== undefined) headers["content-type"] = "application/json";
  try {
    return await fetch(`${base}/api/1.0/ai${path}`, { method, headers, body: body === undefined ? undefined : JSON.stringify(body), signal });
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

/** Sends with the data token; a 401 mints a new token and retries once; a refusal throws an ApiError. */
async function call(workspace: string, request: Request): Promise<Response> {
  let response = await send(workspace, request);
  if (response.status === 401) {
    forgetDataToken(workspace);
    response = await send(workspace, request);
  }
  if (!response.ok) throw new ApiError(response.status, await readJson(response));
  return response;
}

function endpointPath(name: string): string {
  return `/serving-endpoints/${encodeURIComponent(name)}`;
}

// Agent runs ----------------------------------------------------------------------

/** One server-sent event of an agent stream: its `event:` name (default "message") and its joined `data:` lines. */
export type SseEvent = { event: string; data: string };

/** Parses every complete event in `buffer`; the incomplete tail comes back as `rest`; `data: [DONE]` finishes. */
export function parseAgentSse(buffer: string): { events: SseEvent[]; rest: string; finished: boolean } {
  const blocks = buffer.replace(/\r\n/g, "\n").split("\n\n");
  const rest = blocks.pop() ?? "";
  const events: SseEvent[] = [];
  for (const block of blocks) {
    let event = "message";
    const data: string[] = [];
    for (const line of block.split("\n")) {
      if (line.startsWith("event:")) event = line.slice(6).trim();
      else if (line.startsWith("data:")) data.push(line.slice(5).replace(/^ /, ""));
    }
    if (data.length === 0) continue;
    const joined = data.join("\n");
    if (joined.trim() === "[DONE]") return { events, rest: "", finished: true };
    events.push({ event, data: joined });
  }
  return { events, rest, finished: false };
}

export type AgentCompletion = {
  choices?: { message?: { role?: string; content?: string | null }; finish_reason?: string | null }[];
  usage?: { prompt_tokens?: number; completion_tokens?: number; total_tokens?: number } | null;
  steps?: AgentRunStep[];
};

export type AgentRun = {
  /** The final answer (empty when the run stopped without one). */
  answer: string;
  /** "stop", or "max_steps" when the agent's step limit ended the run. */
  finishReason: string | null;
  steps: AgentRunStep[];
  usage: AgentCompletion["usage"] | null;
  /** The run's trace id (x-lake-trace-id). */
  traceId: string | null;
};

function runOf(completion: AgentCompletion | undefined, traceId: string | null, streamed: AgentRunStep[]): AgentRun {
  const choice = completion?.choices?.[0];
  return {
    answer: choice?.message?.content ?? "",
    finishReason: choice?.finish_reason ?? null,
    steps: completion?.steps && completion.steps.length > 0 ? completion.steps : streamed,
    usage: completion?.usage ?? null,
    traceId,
  };
}

function parseJson<T>(text: string): T | undefined {
  try {
    return JSON.parse(text) as T;
  } catch {
    return undefined;
  }
}

/**
 * Runs an agent endpoint (createChatCompletion with stream: true, model =
 * the endpoint): `onStep` gets each model turn and tool call as the gateway
 * reports it; resolves with the final answer, the steps and the trace id.
 * An `error` event rejects with its error code and message.
 */
export async function runAgent(
  workspace: string,
  request: { model: string; messages: ChatMessage[] },
  onStep: (step: AgentRunStep) => void,
  signal?: AbortSignal,
): Promise<AgentRun> {
  const response = await call(workspace, { method: "POST", path: "/v1/chat/completions", body: { ...request, stream: true }, signal });
  const traceId = response.headers.get("x-lake-trace-id")?.trim() || null;
  const isStream = response.headers.get("content-type")?.includes("text/event-stream");
  if (!isStream || !response.body) {
    const whole = (await readJson(response)) as AgentCompletion | undefined;
    (whole?.steps ?? []).forEach(onStep);
    return runOf(whole, traceId, []);
  }
  const reader = response.body.getReader();
  const decoder = new TextDecoder();
  const streamed: AgentRunStep[] = [];
  let completion: AgentCompletion | undefined;
  let buffer = "";
  const handle = ({ event, data }: SseEvent) => {
    if (event === "step") {
      const step = parseJson<AgentRunStep>(data);
      if (step) {
        streamed.push(step);
        onStep(step);
      }
    } else if (event === "completion") {
      completion = parseJson<AgentCompletion>(data);
    } else if (event === "error") {
      const body = parseJson<{ error_code?: string; message?: string }>(data) ?? {};
      const status = contract.errors.find((e) => e.code === body.error_code)?.http ?? 500;
      throw new ApiError(Number(status), body);
    }
  };
  for (;;) {
    const { value, done } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true });
    const parsed = parseAgentSse(buffer);
    buffer = parsed.rest;
    try {
      parsed.events.forEach(handle);
    } catch (error) {
      await reader.cancel().catch(() => undefined);
      throw error;
    }
    if (parsed.finished) {
      await reader.cancel().catch(() => undefined);
      break;
    }
  }
  if (buffer.trim()) parseAgentSse(`${buffer}\n\n`).events.forEach(handle);
  return runOf(completion, traceId, streamed);
}

// Evaluation datasets ----------------------------------------------------------------

/** Queues examples for the dataset's table as the caller (MODIFY); answers how many were queued. */
export async function appendEvaluationRows(workspace: string, table: string, rows: EvaluationExample[]): Promise<number> {
  const response = await call(workspace, { method: "POST", path: `/evaluation-datasets/${encodeURIComponent(table)}/rows`, body: { rows } });
  const data = (await readJson(response)) as { queued?: number } | undefined;
  return data?.queued ?? rows.length;
}

// Review labels -------------------------------------------------------------------------

export type CreateAssessment = {
  trace_id: string;
  rating: "up" | "down";
  rationale?: string | null;
  expected_response?: string | null;
  request?: string | null;
  response?: string | null;
  dataset?: string | null;
};

/** Labels one trace of the endpoint (CAN_QUERY); with dataset, the example is appended to it as well. */
export async function createTraceAssessment(workspace: string, endpoint: string, body: CreateAssessment): Promise<{ assessment_id: string; appended_to?: string | null }> {
  const response = await call(workspace, { method: "POST", path: `${endpointPath(endpoint)}/assessments`, body });
  return ((await readJson(response)) ?? { assessment_id: "" }) as { assessment_id: string; appended_to?: string | null };
}

/** Labels of the endpoint's traces, newest first (SELECT on its assessments table). */
export async function listTraceAssessments(workspace: string, endpoint: string, query: { traceId?: string; maxResults?: number } = {}): Promise<TraceAssessment[]> {
  const params = new URLSearchParams();
  if (query.traceId) params.set("trace_id", query.traceId);
  if (query.maxResults) params.set("max_results", String(query.maxResults));
  const suffix = params.size > 0 ? `?${params}` : "";
  const data = (await readJson(await call(workspace, { method: "GET", path: `${endpointPath(endpoint)}/assessments${suffix}` }))) as { assessments?: TraceAssessment[] } | undefined;
  return data?.assessments ?? [];
}
