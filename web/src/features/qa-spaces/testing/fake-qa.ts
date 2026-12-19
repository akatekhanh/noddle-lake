// MSW handlers for Q&A spaces in the feature's tests: a metastore store of
// spaces with an ACL per principal (curation hidden below CAN_EDIT), the
// workspace's chat default, and an AI gateway keeping conversations whose
// next answer is scripted as SSE events (qaStore.script) or refused
// (qaStore.refuse). Install with server.use(...fakeQaHandlers); reset with
// resetQa().
import { http, HttpResponse } from "msw";
import { db, FAKE_AI_GATEWAY_URL } from "@/test/msw/fake-db";
import { caller } from "@/test/msw/fake-metastore";
import type { QaBenchmarkAnswer, QaConversation, QaDefinition, QaLevel, QaMessage, QaSpace } from "../api";
import type { QaEvent } from "../events";
import { LADDER, newDefinition } from "../model";

const LAKE = "*/api/1.0/lake";
const AI = `${FAKE_AI_GATEWAY_URL}/api/1.0/ai/qa-spaces`;

type Stored = { id: string; owner: string; def: QaDefinition; acl: Record<string, QaLevel>; updated_at: number };
type Conversation = QaConversation & { asker: string; messages: QaMessage[] };

export const qaStore: {
  spaces: Stored[];
  conversations: Conversation[];
  chatDefault: string | null;
  /** Events of the next answer (the done event's message is recorded). */
  script: QaEvent[];
  /** Refuses the next ask before the stream (JSON error). */
  refuse: { status: number; code: string; message: string } | null;
  asks: string[];
  ratings: { messageId: string; rating: string; comment: string | null }[];
  benchmarks: QaBenchmarkAnswer[];
} = { spaces: [], conversations: [], chatDefault: "chat-default", script: [], refuse: null, asks: [], ratings: [], benchmarks: [] };

export function resetQa() {
  Object.assign(qaStore, { spaces: [], conversations: [], chatDefault: "chat-default", script: [], refuse: null, asks: [], ratings: [], benchmarks: [] });
}

export function seedSpace(def: Partial<QaDefinition> = {}, extra: Partial<Stored> = {}): Stored {
  const s: Stored = { id: crypto.randomUUID(), owner: "ann", def: { ...newDefinition("Sales"), ...def }, acl: {}, updated_at: 1_700_000_000_000, ...extra };
  qaStore.spaces.push(s);
  return s;
}

function levelOf(s: Stored): QaLevel | null {
  if (s.owner === caller.principal) return "IS_OWNER";
  return s.acl[caller.principal] ?? null;
}

const at = (level: QaLevel | null, wanted: QaLevel) => level !== null && LADDER.indexOf(level) >= LADDER.indexOf(wanted);
const fail = (status: number, code: string, message: string) => HttpResponse.json({ error_code: code, message: `${code}: ${message}` }, { status });

function view(s: Stored): QaSpace {
  const level = levelOf(s);
  const curation = at(level, "CAN_EDIT");
  const def = curation ? s.def : { ...s.def, instructions: null, trusted_queries: [], benchmarks: [] };
  return { id: s.id, owner: s.owner, caller_level: level, definition: def, curation_visible: curation, created_at: s.updated_at, created_by: s.owner, updated_at: s.updated_at, updated_by: s.owner };
}

function find(id: string, wanted: QaLevel): Stored | Response {
  const s = qaStore.spaces.find((x) => x.id === id);
  const level = s ? levelOf(s) : null;
  if (!s || !level) return fail(404, "NOT_FOUND", "Q&A space not found");
  if (!at(level, wanted)) return fail(403, "PERMISSION_DENIED", `you do not have ${wanted} on this Q&A space.`);
  return s;
}

function tokenOk(request: Request): boolean {
  const token = request.headers.get("authorization")?.replace(/^Bearer /, "") ?? "";
  return db.current.dataTokens.includes(token);
}

function sse(events: QaEvent[]): Response {
  const body = events.map((e) => `event: ${e.type}\ndata: ${JSON.stringify(e.data)}\n\n`).join("");
  return new HttpResponse(body, { headers: { "content-type": "text/event-stream" } });
}

/** The message a scripted answer leaves in its conversation. */
function messageOf(question: string, events: QaEvent[]): QaMessage | null {
  const pick = <T extends QaEvent["type"]>(type: T) => events.find((e) => e.type === type)?.data as Extract<QaEvent, { type: T }>["data"] | undefined;
  const done = pick("done");
  if (!done) return null;
  const sql = pick("sql");
  return {
    id: done.message_id,
    question,
    status: done.status,
    sql: sql?.sql ?? null,
    explanation: done.explanation ?? null,
    trusted: sql?.trusted ?? false,
    trusted_question: sql?.trusted_question ?? null,
    parameters: sql?.parameters ?? [],
    chart: pick("chart") ?? null,
    tables_used: sql?.tables_used ?? [],
    created_at: Date.now(),
    feedback: null,
  };
}

function ownConversation(spaceId: string, id: string): Conversation | undefined {
  return qaStore.conversations.find((c) => c.id === id && c.space_id === spaceId && c.asker === caller.principal);
}

export const fakeQaHandlers = [
  http.get(`${LAKE}/qa-spaces`, () => {
    const visible = qaStore.spaces.filter((s) => levelOf(s) !== null);
    return HttpResponse.json({
      spaces: visible.map((s) => ({ id: s.id, title: s.def.title, description: s.def.description ?? null, owner: s.owner, caller_level: levelOf(s), warehouse_id: s.def.warehouse_id ?? null, asset_count: s.def.assets?.length ?? 0, updated_at: s.updated_at })),
      next_page_token: null,
    });
  }),
  http.post(`${LAKE}/qa-spaces`, async ({ request }) => HttpResponse.json(view(seedSpace((await request.json()) as QaDefinition, { owner: caller.principal })), { status: 201 })),
  http.get(`${LAKE}/qa-spaces/:id`, ({ params }) => {
    const s = find(String(params.id), "CAN_VIEW");
    return s instanceof Response ? s : HttpResponse.json(view(s));
  }),
  http.put(`${LAKE}/qa-spaces/:id`, async ({ params, request }) => {
    const s = find(String(params.id), "CAN_EDIT");
    if (s instanceof Response) return s;
    s.def = (await request.json()) as QaDefinition;
    s.updated_at += 1000;
    return HttpResponse.json(view(s));
  }),
  http.delete(`${LAKE}/qa-spaces/:id`, ({ params }) => {
    const s = find(String(params.id), "CAN_MANAGE");
    if (s instanceof Response) return s;
    qaStore.spaces = qaStore.spaces.filter((x) => x.id !== s.id);
    return new HttpResponse(null, { status: 204 });
  }),
  http.get(`${LAKE}/workspaces/:id/ai-functions`, () => HttpResponse.json({ chat_endpoint: qaStore.chatDefault })),

  // AI gateway ----------------------------------------------------------------
  http.post(`${AI}/:space/conversations`, async ({ params, request }) => {
    if (!tokenOk(request)) return fail(401, "UNAUTHENTICATED", "bad data token");
    const s = find(String(params.space), "CAN_RUN");
    if (s instanceof Response) return s;
    const body = (await request.json()) as { title?: string };
    const c: Conversation = { id: crypto.randomUUID(), space_id: s.id, title: body.title ?? "New conversation", created_at: Date.now(), updated_at: Date.now(), asker: caller.principal, messages: [] };
    qaStore.conversations.unshift(c);
    return HttpResponse.json({ ...c, asker: undefined }, { status: 201 });
  }),
  http.get(`${AI}/:space/conversations`, ({ params }) => {
    const s = find(String(params.space), "CAN_RUN");
    if (s instanceof Response) return s;
    const mine = qaStore.conversations.filter((c) => c.space_id === s.id && c.asker === caller.principal);
    return HttpResponse.json({ conversations: mine.map(({ id, space_id, title, created_at, updated_at }) => ({ id, space_id, title, created_at, updated_at })) });
  }),
  http.get(`${AI}/:space/conversations/:id`, ({ params }) => {
    const c = ownConversation(String(params.space), String(params.id));
    return c ? HttpResponse.json(c) : fail(404, "NOT_FOUND", "conversation not found");
  }),
  http.post(`${AI}/:space/conversations/:id/messages`, async ({ params, request }) => {
    if (!tokenOk(request)) return fail(401, "UNAUTHENTICATED", "bad data token");
    const s = find(String(params.space), "CAN_RUN");
    if (s instanceof Response) return s;
    const c = ownConversation(s.id, String(params.id));
    if (!c) return fail(404, "NOT_FOUND", "conversation not found");
    const { content } = (await request.json()) as { content: string };
    qaStore.asks.push(content);
    if (qaStore.refuse) {
      const { status, code, message } = qaStore.refuse;
      return fail(status, code, message);
    }
    const events = qaStore.script;
    const message = messageOf(content, events);
    if (message) c.messages.push(message);
    return sse(events);
  }),
  http.post(`${AI}/:space/conversations/:id/messages/:message/feedback`, async ({ params, request }) => {
    const c = ownConversation(String(params.space), String(params.id));
    const m = c?.messages.find((x) => x.id === String(params.message));
    if (!m) return fail(404, "NOT_FOUND", "message not found");
    const body = (await request.json()) as { rating: "up" | "down"; comment?: string | null };
    m.feedback = { rating: body.rating, comment: body.comment ?? null, at: Date.now() };
    qaStore.ratings.push({ messageId: m.id, rating: body.rating, comment: body.comment ?? null });
    return HttpResponse.json(m);
  }),
  http.post(`${AI}/:space/benchmarks/run`, ({ params }) => {
    const s = find(String(params.space), "CAN_EDIT");
    return s instanceof Response ? s : HttpResponse.json({ results: qaStore.benchmarks });
  }),
];
