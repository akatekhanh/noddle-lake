// A fake query gateway: answers runServingQuery for the marts in the fake db.
// Tests put rows in `gateway.results` (by mart name) and may force an error.
import { http, HttpResponse } from "msw";
import type { QueryResult } from "@/lib/gateway/run-query";
import { db } from "./fake-db";
import { FAKE_GATEWAY_URL } from "./fake-serving";

type Forced = { status: number; code: string; message: string };

export const gateway: { results: Record<string, QueryResult>; force: Forced | null; calls: { sql: string; token: string | null }[] } = {
  results: {},
  force: null,
  calls: [],
};

export function resetFakeGateway() {
  gateway.results = {};
  gateway.force = null;
  gateway.calls = [];
}

export const fakeGatewayHandlers = [
  http.post(`${FAKE_GATEWAY_URL}/api/1.0/lake/query`, async ({ request }) => {
    const { sql } = (await request.json()) as { sql: string };
    const token = request.headers.get("authorization")?.replace(/^Bearer /, "") ?? null;
    gateway.calls.push({ sql, token });
    if (!token || !db.current.dataTokens.includes(token)) {
      return HttpResponse.json({ error_code: "UNAUTHENTICATED", message: "UNAUTHENTICATED: bad data token" }, { status: 401 });
    }
    if (gateway.force) {
      const { status, code, message } = gateway.force;
      return HttpResponse.json({ error_code: code, message: `${code}: ${message}` }, { status });
    }
    const name = /from\s+([A-Za-z0-9_]+)/i.exec(sql)?.[1] ?? "";
    const result = gateway.results[name];
    if (!result) return HttpResponse.json({ error_code: "INVALID_PARAMETER_VALUE", message: `INVALID_PARAMETER_VALUE: ${name} is not a mart of this workspace` }, { status: 400 });
    return HttpResponse.json(result);
  }),
];
