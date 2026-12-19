import { ApiError } from "@/lib/api/errors";
import type { components } from "@/lib/api/schema";
import { AiGatewayUnreachableError, aiGatewayBaseUrl } from "@/lib/gateway/ai-gateway";
import { dataTokenFor, forgetDataToken } from "@/lib/gateway/data-token";

// Calls of one serving endpoint on the AI gateway (data plane) that the
// shared client does not cover: traces (listServingEndpointTraces,
// getServingEndpointTrace) and invocations with their phase-13 response
// headers (x-lake-served-entity, x-lake-fallback-from, x-lake-trace-id;
// Retry-After on 429). Same mechanism as the shared client: the browser
// calls the gateway directly with a data token, a 401 mints a new token and
// retries once, and payloads never pass through the control plane.

export type TraceSummary = components["schemas"]["TraceSummary"];
type RawSpan = components["schemas"]["TraceSpan"];
/** A span with its attributes and events as JSON values. */
export type TraceSpan = Omit<RawSpan, "attributes" | "events"> & { attributes?: Record<string, unknown>; events?: Record<string, unknown>[] };
export type Trace = { trace_id: string; spans: TraceSpan[] };

type Request = { method: "GET" | "POST"; path: string; body?: unknown };

function endpointPath(name: string): string {
  return `/serving-endpoints/${encodeURIComponent(name)}`;
}

/** The OTLP/HTTP JSON trace endpoint of `name` (POST, for SDK exporters). */
export function tracesUrl(gatewayBase: string, name: string): string {
  return `${gatewayBase}/api/1.0/ai${endpointPath(name)}/traces`;
}

async function send(workspace: string, { method, path, body }: Request): Promise<Response> {
  const token = await dataTokenFor(workspace);
  const base = aiGatewayBaseUrl(token.ai_gateway_url);
  const headers: Record<string, string> = { authorization: `Bearer ${token.token}` };
  if (body !== undefined) headers["content-type"] = "application/json";
  try {
    return await fetch(`${base}/api/1.0/ai${path}`, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
  } catch {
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

/** The error of a refused call; a 429 names the seconds Retry-After gives. */
async function failure(response: Response): Promise<ApiError> {
  const body = ((await readJson(response)) ?? {}) as { error_code?: string; message?: string };
  const retry = response.status === 429 ? Number(response.headers.get("retry-after")) : NaN;
  if (Number.isFinite(retry) && retry > 0) {
    const message = (body.message ?? "A rate limit of this endpoint is used up.").replace(/\.?$/, ".");
    return new ApiError(429, { ...body, message: `${message} Try again in ${retry} s.` });
  }
  return new ApiError(response.status, body);
}

async function call(workspace: string, request: Request): Promise<Response> {
  let response = await send(workspace, request);
  if (response.status === 401) {
    forgetDataToken(workspace);
    response = await send(workspace, request);
  }
  if (!response.ok) throw await failure(response);
  return response;
}

export type TraceQuery = { startTime: number; endTime: number; maxResults?: number; errorsOnly?: boolean };

/** Recent traces of the endpoint, newest first (SELECT on its traces table). */
export async function listTraces(workspace: string, name: string, query: TraceQuery): Promise<TraceSummary[]> {
  const params = new URLSearchParams({ start_time: String(query.startTime), end_time: String(query.endTime) });
  if (query.maxResults) params.set("max_results", String(query.maxResults));
  if (query.errorsOnly) params.set("errors_only", "true");
  const data = (await readJson(await call(workspace, { method: "GET", path: `${endpointPath(name)}/traces?${params}` }))) as { traces?: TraceSummary[] } | undefined;
  return data?.traces ?? [];
}

/** Every span of one trace, by start time. */
export async function getTrace(workspace: string, name: string, traceId: string): Promise<Trace> {
  const data = (await readJson(await call(workspace, { method: "GET", path: `${endpointPath(name)}/traces/${encodeURIComponent(traceId)}` }))) as Partial<Trace> | undefined;
  return { trace_id: data?.trace_id ?? traceId, spans: data?.spans ?? [] };
}

export type Invocation = {
  body: Record<string, unknown>;
  /** The served entity that answered (x-lake-served-entity), when the gateway exposes it. */
  servedEntity: string | null;
  /** Entities tried first that failed (x-lake-fallback-from). */
  fallbackFrom: string[];
  /** The gateway span's trace id (x-lake-trace-id). */
  traceId: string | null;
};

/** queryServingEndpoint with the routing headers of the answer. */
export async function invokeEndpoint(workspace: string, name: string, body: Record<string, unknown>): Promise<Invocation> {
  const response = await call(workspace, { method: "POST", path: `${endpointPath(name)}/invocations`, body });
  const header = (key: string) => response.headers.get(key)?.trim() || null;
  return {
    body: ((await readJson(response)) ?? {}) as Record<string, unknown>,
    servedEntity: header("x-lake-served-entity"),
    fallbackFrom: (header("x-lake-fallback-from") ?? "")
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean),
    traceId: header("x-lake-trace-id"),
  };
}
