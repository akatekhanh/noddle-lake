// MSW handlers for query insights (openapi "Phase 8"): listQueryHistory on
// the control plane (M1 only), getStatementProfile on the fake query gateway
// (M2), and compute health with worker samples for computes a test seeds
// with seedHealth (other computes fall through to fake-compute's health).
// Its state hangs off db.current, so resetFakeMetastore resets it too.
import { http, HttpResponse } from "msw";
import type { ComputeHealth, QueryHistoryEntry, StatementProfile } from "@/lib/api/endpoints/insights";
import { db, type FakeDb } from "./fake-db";
import { caller } from "./fake-metastore";
import { FAKE_GATEWAY_URL } from "./fake-serving";
import { checkToken, holdsOnCompute } from "./fake-warehouse";

const LAKE = "*/api/1.0/lake";
const T0 = Date.UTC(2026, 11, 1);
export const HISTORY_PAGE_SIZE = 50;

export type FakeInsightsState = {
  /** Every history entry; the fake lists the caller's own plus those on computes it may monitor. */
  history: QueryHistoryEntry[];
  /** Profiles by statement id (M2, data plane). */
  profiles: Record<string, StatementProfile>;
  /** Health by compute id, served instead of fake-compute's derived health. */
  health: Record<string, ComputeHealth>;
  /** Query strings of every history call, in order. */
  historyQueries: URLSearchParams[];
  /** Statement ids whose profile was requested from the gateway. */
  profileCalls: string[];
};

const states = new WeakMap<FakeDb, FakeInsightsState>();

export function insightsState(): FakeInsightsState {
  let state = states.get(db.current);
  if (!state) {
    state = { history: [], profiles: {}, health: {}, historyQueries: [], profileCalls: [] };
    states.set(db.current, state);
  }
  return state;
}

export function seedHistory(extra: Partial<QueryHistoryEntry> & { compute_id: string }): QueryHistoryEntry {
  const entry: QueryHistoryEntry = {
    statement_id: crypto.randomUUID(),
    principal: "ann",
    compute_name: "analytics",
    source: "sql_editor",
    statement_kind: "SELECT",
    tables: ["sales.raw.orders"],
    status: "succeeded",
    error_class: null,
    started_at: T0 + insightsState().history.length * 60_000,
    duration_ms: 1200,
    rows: 2,
    bytes_read: 4096,
    ...extra,
  };
  insightsState().history.push(entry);
  return entry;
}

export function seedProfile(statementId: string, extra: Partial<StatementProfile> = {}): StatementProfile {
  const profile: StatementProfile = {
    statement_id: statementId,
    statement: "SELECT region, count(*) FROM sales.raw.orders GROUP BY region",
    operators: [
      { id: 1, parent_id: null, name: "PROJECTION", rows: 2, time_ms: 1, memory_bytes: 1024, spill_bytes: 0 },
      { id: 2, parent_id: 1, name: "HASH_GROUP_BY", rows: 2, time_ms: 40, memory_bytes: 8 * 1024 * 1024, spill_bytes: 0 },
      { id: 3, parent_id: 2, name: "TABLE_SCAN", rows: 1000, time_ms: 80, memory_bytes: 2 * 1024 * 1024, spill_bytes: 3 * 1024 * 1024 },
    ],
    ...extra,
  };
  insightsState().profiles[statementId] = profile;
  return profile;
}

export function seedHealth(health: ComputeHealth): ComputeHealth {
  insightsState().health[health.compute_id] = health;
  return health;
}

function error(status: number, code: string, message: string) {
  return HttpResponse.json({ error_code: code, message: `${code}: ${message}` }, { status });
}

function matches(entry: QueryHistoryEntry, query: URLSearchParams): boolean {
  const num = (key: string) => (query.get(key) === null ? null : Number(query.get(key)));
  const start = num("start_time");
  const end = num("end_time");
  const minDuration = num("min_duration_ms");
  return (
    (!query.get("compute_id") || entry.compute_id === query.get("compute_id")) &&
    (!query.get("principal") || entry.principal === query.get("principal")) &&
    (!query.get("status") || entry.status === query.get("status")) &&
    (start === null || entry.started_at >= start) &&
    (end === null || entry.started_at < end) &&
    (minDuration === null || (entry.duration_ms ?? 0) >= minDuration)
  );
}

export const fakeInsightsHandlers = [
  http.get(`${LAKE}/query-history`, ({ request }) => {
    const query = new URL(request.url).searchParams;
    insightsState().historyQueries.push(query);
    const entries = insightsState()
      .history.filter((e) => e.principal === caller.principal || holdsOnCompute(e.compute_id, "CAN_MONITOR"))
      .filter((e) => matches(e, query))
      .sort((a, b) => b.started_at - a.started_at);
    const offset = Number(query.get("page_token") ?? 0);
    const page = entries.slice(offset, offset + HISTORY_PAGE_SIZE);
    const next = offset + HISTORY_PAGE_SIZE < entries.length ? String(offset + HISTORY_PAGE_SIZE) : null;
    return HttpResponse.json({ entries: page, next_page_token: next });
  }),
  http.get(`${LAKE}/computes/:id/health`, ({ params }) => {
    const health = insightsState().health[String(params.id)];
    if (!health) return undefined;
    if (!holdsOnCompute(health.compute_id, "CAN_MONITOR")) return error(403, "PERMISSION_DENIED", "you need CAN_MONITOR");
    return HttpResponse.json(health);
  }),
  http.get(`${FAKE_GATEWAY_URL}/api/1.0/lake/statements/:id/profile`, ({ request, params }) => {
    const refused = checkToken(request);
    if (refused) return refused;
    const id = String(params.id);
    insightsState().profileCalls.push(id);
    const entry = insightsState().history.find((e) => e.statement_id === id);
    const profile = insightsState().profiles[id];
    if (!entry || !profile) return error(404, "NOT_FOUND", "no such statement");
    if (entry.principal !== caller.principal && !holdsOnCompute(entry.compute_id, "CAN_MONITOR")) {
      return error(403, "PERMISSION_DENIED", "only the author and CAN_MONITOR holders see a statement's text and profile");
    }
    return HttpResponse.json(profile);
  }),
];
