// MSW fakes of the AI platform (business-spec ai, openapi "Phase 10"):
// serving endpoints (CRUD, usage), vector search endpoints and indexes,
// feature tables on the metastore, and the AI gateway in the data plane
// (invocations, an SSE chat stream, embeddings, vector index queries) at
// FAKE_AI_GATEWAY_URL (DataToken.ai_gateway_url) with data-token checks.
// Callers' levels come from `ai.current.levels` (default CAN_MANAGE for the
// creator, else none).
import { http, HttpResponse } from "msw";
import type {
  CreateServingEndpoint,
  FeatureTable,
  ServingEndpoint,
  ServingEndpointConfig,
  ServingLevel,
  UsageBucket,
  VectorIndex,
  VectorSearchEndpoint,
} from "@/lib/api/endpoints/ai";
import { db, FAKE_AI_GATEWAY_URL } from "./fake-db";
import { caller } from "./fake-metastore";

const LAKE = "*/api/1.0/lake";
const GATEWAY = `${FAKE_AI_GATEWAY_URL}/api/1.0/ai`;
const T0 = Date.UTC(2026, 11, 1);

type Forced = { status: number; code: string; message: string };

export type AiState = {
  endpoints: ServingEndpoint[];
  /** Caller level per `${principal}:${endpoint}`; the creator holds CAN_MANAGE unless set. */
  levels: Record<string, ServingLevel | null>;
  usage: Record<string, UsageBucket[]>;
  vectorEndpoints: VectorSearchEndpoint[];
  indexes: VectorIndex[];
  /** Rows a vector query answers, by index name. */
  vectorRows: Record<string, { columns: string[]; rows: unknown[][] }>;
  featureTables: FeatureTable[];
  /** Words the fake chat streams back (one SSE event each). */
  chatReply: string[];
  /** Usage the last chunk of the chat stream carries (null: none). */
  chatUsage: { prompt_tokens: number; completion_tokens: number } | null;
  /** Error forced on the next gateway call. */
  force: Forced | null;
  /** Requests in order: which operation, with which body. */
  calls: { op: string; name?: string; body: unknown; token: string | null }[];
};

export const ai: { current: AiState } = { current: emptyAi() };

export function emptyAi(): AiState {
  return {
    endpoints: [],
    levels: {},
    usage: {},
    vectorEndpoints: [],
    indexes: [],
    vectorRows: {},
    featureTables: [],
    chatReply: ["Hello", " from", " the", " gateway."],
    chatUsage: { prompt_tokens: 12, completion_tokens: 4 },
    force: null,
    calls: [],
  };
}

export function resetFakeAi() {
  ai.current = emptyAi();
}

function error(status: number, code: string, message: string) {
  return HttpResponse.json({ error_code: code, message: `${code}: ${message}` }, { status });
}

function levelOf(endpoint: ServingEndpoint, principal = caller.principal): ServingLevel | null {
  const key = `${principal}:${endpoint.name}`;
  if (key in ai.current.levels) return ai.current.levels[key] ?? null;
  return endpoint.creator === principal ? "CAN_MANAGE" : null;
}

const RANK: Record<ServingLevel, number> = { CAN_VIEW: 1, CAN_QUERY: 2, CAN_MANAGE: 3 };

function holds(endpoint: ServingEndpoint, level: ServingLevel): boolean {
  const held = levelOf(endpoint);
  return held !== null && RANK[held] >= RANK[level];
}

function withLevel(endpoint: ServingEndpoint): ServingEndpoint {
  return { ...endpoint, caller_level: levelOf(endpoint) };
}

/** Seeds a serving endpoint (tests). */
export function seedServingEndpoint(name: string, extra: Partial<ServingEndpoint> = {}, config: Partial<ServingEndpointConfig> = {}): ServingEndpoint {
  const endpoint: ServingEndpoint = {
    id: crypto.randomUUID(),
    name,
    state: "READY",
    creator: caller.principal,
    created_at: T0,
    ...extra,
    config: {
      served_entities: [{ name: `${name}-1`, entity_name: "main.ml.churn", entity_version: "1", compute_size: "Small", scale_to_zero: true }],
      traffic: [{ served_entity: `${name}-1`, percentage: 100 }],
      rate_limits: [],
      usage_tracking: true,
      payload_logging: false,
      guardrails: null,
      ...config,
    },
  };
  ai.current.endpoints.push(endpoint);
  return endpoint;
}

export function seedVectorEndpoint(name: string, extra: Partial<VectorSearchEndpoint> = {}): VectorSearchEndpoint {
  const endpoint: VectorSearchEndpoint = { id: crypto.randomUUID(), name, state: "ONLINE", index_count: 0, creator: caller.principal, caller_level: "CAN_MANAGE", ...extra };
  ai.current.vectorEndpoints.push(endpoint);
  return endpoint;
}

export function seedVectorIndex(name: string, extra: Partial<VectorIndex> = {}): VectorIndex {
  const index: VectorIndex = {
    name,
    endpoint_name: "vs-main",
    source_table: "main.docs.articles",
    primary_key: "id",
    status: "ONLINE",
    indexed_rows: 1200,
    last_synced_snapshot: 7,
    ...extra,
  };
  ai.current.indexes.push(index);
  return index;
}

function bearer(request: Request): string | null {
  return request.headers.get("authorization")?.replace(/^Bearer /, "") ?? null;
}

/** Data-token and forced-error checks of every gateway call; null lets the call through. */
function gatewayRefusal(request: Request): Response | null {
  const token = bearer(request);
  if (!token || !db.current.dataTokens.includes(token)) return error(401, "UNAUTHENTICATED", "bad data token");
  const forced = ai.current.force;
  if (forced) {
    ai.current.force = null;
    return error(forced.status, forced.code, forced.message);
  }
  return null;
}

function endpointFor(name: string): ServingEndpoint | undefined {
  return ai.current.endpoints.find((e) => e.name === name);
}

/** A chat completion as server-sent events: a role chunk, one chunk per word, usage, [DONE]. */
function chatStream(): Response {
  const encoder = new TextEncoder();
  const { chatReply, chatUsage } = ai.current;
  const events = [
    { choices: [{ delta: { role: "assistant" } }] },
    ...chatReply.map((word) => ({ choices: [{ delta: { content: word } }] })),
    ...(chatUsage ? [{ choices: [], usage: { ...chatUsage, total_tokens: chatUsage.prompt_tokens + chatUsage.completion_tokens } }] : []),
  ];
  const body = new ReadableStream<Uint8Array>({
    start(controller) {
      for (const event of events) controller.enqueue(encoder.encode(`data: ${JSON.stringify(event)}\n\n`));
      controller.enqueue(encoder.encode("data: [DONE]\n\n"));
      controller.close();
    },
  });
  return new HttpResponse(body, { headers: { "content-type": "text/event-stream" } });
}

const metastoreHandlers = [
  http.get(`${LAKE}/serving-endpoints`, () =>
    HttpResponse.json({ endpoints: ai.current.endpoints.filter((e) => holds(e, "CAN_VIEW")).map(withLevel) }),
  ),
  http.post(`${LAKE}/serving-endpoints`, async ({ request }) => {
    const body = (await request.json()) as CreateServingEndpoint;
    ai.current.calls.push({ op: "createServingEndpoint", body, token: null });
    if (endpointFor(body.name)) return error(409, "ALREADY_EXISTS", `serving endpoint ${body.name} exists`);
    const { name, ...config } = body;
    const endpoint: ServingEndpoint = { id: crypto.randomUUID(), name, state: "NOT_READY", creator: caller.principal, created_at: Date.now(), config };
    ai.current.endpoints.push(endpoint);
    return HttpResponse.json(withLevel(endpoint), { status: 201 });
  }),
  http.get(`${LAKE}/serving-endpoints/:name`, ({ params }) => {
    const endpoint = endpointFor(String(params.name));
    if (!endpoint || !holds(endpoint, "CAN_VIEW")) return error(404, "NOT_FOUND", "no such serving endpoint");
    return HttpResponse.json(withLevel(endpoint));
  }),
  http.put(`${LAKE}/serving-endpoints/:name`, async ({ params, request }) => {
    const endpoint = endpointFor(String(params.name));
    if (!endpoint) return error(404, "NOT_FOUND", "no such serving endpoint");
    if (!holds(endpoint, "CAN_MANAGE")) return error(403, "PERMISSION_DENIED", "needs CAN_MANAGE on the serving endpoint");
    const body = (await request.json()) as ServingEndpointConfig;
    ai.current.calls.push({ op: "updateServingEndpointConfig", name: endpoint.name, body, token: null });
    endpoint.config = body;
    return HttpResponse.json(withLevel(endpoint));
  }),
  http.delete(`${LAKE}/serving-endpoints/:name`, ({ params }) => {
    const endpoint = endpointFor(String(params.name));
    if (!endpoint) return error(404, "NOT_FOUND", "no such serving endpoint");
    if (!holds(endpoint, "CAN_MANAGE")) return error(403, "PERMISSION_DENIED", "needs CAN_MANAGE on the serving endpoint");
    ai.current.endpoints = ai.current.endpoints.filter((e) => e !== endpoint);
    return new HttpResponse(null, { status: 204 });
  }),
  http.get(`${LAKE}/serving-endpoints/:name/usage`, ({ params }) => {
    const endpoint = endpointFor(String(params.name));
    if (!endpoint || !holds(endpoint, "CAN_VIEW")) return error(404, "NOT_FOUND", "no such serving endpoint");
    return HttpResponse.json({ buckets: ai.current.usage[endpoint.name] ?? [] });
  }),

  http.get(`${LAKE}/vector-search/endpoints`, () => HttpResponse.json({ endpoints: ai.current.vectorEndpoints })),
  http.post(`${LAKE}/vector-search/endpoints`, async ({ request }) => {
    const { name } = (await request.json()) as { name: string };
    ai.current.calls.push({ op: "createVectorSearchEndpoint", body: { name }, token: null });
    if (ai.current.vectorEndpoints.some((e) => e.name === name)) return error(409, "ALREADY_EXISTS", `endpoint ${name} exists`);
    const endpoint = seedVectorEndpoint(name, { state: "PROVISIONING" });
    return HttpResponse.json(endpoint, { status: 201 });
  }),
  http.delete(`${LAKE}/vector-search/endpoints/:name`, ({ params }) => {
    ai.current.vectorEndpoints = ai.current.vectorEndpoints.filter((e) => e.name !== params.name);
    ai.current.indexes = ai.current.indexes.filter((i) => i.endpoint_name !== params.name);
    return new HttpResponse(null, { status: 204 });
  }),
  http.post(`${LAKE}/vector-search/indexes`, async ({ request }) => {
    const body = (await request.json()) as Record<string, unknown>;
    ai.current.calls.push({ op: "createVectorIndex", body, token: null });
    const name = String(body.name);
    if (name.split(".").length !== 3) return error(400, "INVALID_PARAMETER_VALUE", "index name must be catalog.schema.index");
    if (ai.current.indexes.some((i) => i.name === name)) return error(409, "ALREADY_EXISTS", `index ${name} exists`);
    const endpoint = ai.current.vectorEndpoints.find((e) => e.name === body.endpoint_name);
    if (!endpoint) return error(404, "NOT_FOUND", "no such vector search endpoint");
    endpoint.index_count = (endpoint.index_count ?? 0) + 1;
    const index = seedVectorIndex(name, {
      endpoint_name: endpoint.name,
      source_table: String(body.source_table),
      primary_key: String(body.primary_key),
      status: "PROVISIONING",
      indexed_rows: 0,
      last_synced_snapshot: null,
    });
    return HttpResponse.json(index, { status: 201 });
  }),
  http.get(`${LAKE}/vector-search/indexes`, ({ request }) => {
    const endpoint = new URL(request.url).searchParams.get("endpoint_name");
    return HttpResponse.json({ indexes: ai.current.indexes.filter((i) => endpoint === null || i.endpoint_name === endpoint) });
  }),
  http.get(`${LAKE}/vector-search/indexes/:name`, ({ params }) => {
    const index = ai.current.indexes.find((i) => i.name === params.name);
    return index ? HttpResponse.json(index) : error(404, "NOT_FOUND", "no such index");
  }),
  http.delete(`${LAKE}/vector-search/indexes/:name`, ({ params }) => {
    ai.current.indexes = ai.current.indexes.filter((i) => i.name !== params.name);
    return new HttpResponse(null, { status: 204 });
  }),
  http.post(`${LAKE}/vector-search/indexes/:name/sync`, ({ params }) => {
    const index = ai.current.indexes.find((i) => i.name === params.name);
    if (!index) return error(404, "NOT_FOUND", "no such index");
    ai.current.calls.push({ op: "syncVectorIndex", name: index.name, body: null, token: null });
    index.status = "SYNCING";
    return HttpResponse.json(index, { status: 202 });
  }),

  http.get(`${LAKE}/feature-tables`, () => HttpResponse.json({ tables: ai.current.featureTables })),
  http.post(`${LAKE}/feature-tables`, async ({ request }) => {
    const body = (await request.json()) as { full_name: string; primary_keys: string[]; timestamp_key?: string; comment?: string };
    ai.current.calls.push({ op: "createFeatureTable", body, token: null });
    if (ai.current.featureTables.some((t) => t.full_name === body.full_name)) return error(409, "ALREADY_EXISTS", `${body.full_name} exists`);
    const table: FeatureTable = {
      full_name: body.full_name,
      primary_keys: body.primary_keys,
      timestamp_key: body.timestamp_key ?? null,
      owner: caller.principal,
      comment: body.comment ?? null,
    };
    ai.current.featureTables.push(table);
    return HttpResponse.json(table, { status: 201 });
  }),
];

const gatewayHandlers = [
  http.post(`${GATEWAY}/serving-endpoints/:name/invocations`, async ({ params, request }) => {
    const body = await request.json();
    ai.current.calls.push({ op: "queryServingEndpoint", name: String(params.name), body, token: bearer(request) });
    const refused = gatewayRefusal(request);
    if (refused) return refused;
    const endpoint = endpointFor(String(params.name));
    if (!endpoint || !holds(endpoint, "CAN_QUERY")) return error(403, "PERMISSION_DENIED", "needs CAN_QUERY on the serving endpoint");
    return HttpResponse.json({ choices: [{ message: { role: "assistant", content: ai.current.chatReply.join("") } }], usage: ai.current.chatUsage });
  }),
  http.post(`${GATEWAY}/v1/chat/completions`, async ({ request }) => {
    const body = (await request.json()) as { model: string; stream?: boolean };
    ai.current.calls.push({ op: "createChatCompletion", name: body.model, body, token: bearer(request) });
    const refused = gatewayRefusal(request);
    if (refused) return refused;
    const endpoint = endpointFor(body.model);
    if (!endpoint || !holds(endpoint, "CAN_QUERY")) return error(403, "PERMISSION_DENIED", "needs CAN_QUERY on the serving endpoint");
    if (body.stream) return chatStream();
    return HttpResponse.json({ choices: [{ message: { role: "assistant", content: ai.current.chatReply.join("") } }], usage: ai.current.chatUsage });
  }),
  http.post(`${GATEWAY}/v1/embeddings`, async ({ request }) => {
    const body = (await request.json()) as { model: string };
    ai.current.calls.push({ op: "createEmbeddings", name: body.model, body, token: bearer(request) });
    const refused = gatewayRefusal(request);
    if (refused) return refused;
    return HttpResponse.json({ data: [{ embedding: [0.1, 0.2, 0.3], index: 0 }] });
  }),
  http.post(`${GATEWAY}/vector-search/indexes/:name/query`, async ({ params, request }) => {
    const body = (await request.json()) as { columns?: string[]; num_results: number };
    ai.current.calls.push({ op: "queryVectorIndex", name: String(params.name), body, token: bearer(request) });
    const refused = gatewayRefusal(request);
    if (refused) return refused;
    const answer = ai.current.vectorRows[String(params.name)];
    if (!answer) return error(404, "NOT_FOUND", "no such index");
    // Only the requested columns (business-spec ai.vector_search), score last.
    const wanted = body.columns && body.columns.length > 0 ? [...body.columns.filter((c) => answer.columns.includes(c)), "score"] : answer.columns;
    const picks = wanted.map((c) => answer.columns.indexOf(c));
    return HttpResponse.json({ columns: wanted, rows: answer.rows.slice(0, body.num_results).map((row) => picks.map((i) => row[i])) });
  }),
];

export const fakeAiHandlers = [...metastoreHandlers, ...gatewayHandlers];
