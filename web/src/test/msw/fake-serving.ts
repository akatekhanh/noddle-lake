// MSW handlers for serving over the fake db: marts and data tokens. A new
// mart's copy job is recorded as pending, as createMart does.
import { http, HttpResponse } from "msw";
import type { Mart } from "@/lib/api/types";
import { db, FAKE_GATEWAY_URL, seedJob, TEST_WORKSPACE } from "./fake-db";
import { caller } from "./fake-metastore";

const LAKE = "*/api/1.0/lake";
export { FAKE_GATEWAY_URL };

function error(status: number, code: string, message: string) {
  return HttpResponse.json({ error_code: code, message: `${code}: ${message}` }, { status });
}

export const fakeServingHandlers = [
  http.post(`${LAKE}/data-tokens`, () => {
    const token = `token-${db.current.dataTokens.length + 1}`;
    db.current.dataTokens.push(token);
    return HttpResponse.json({ token, expires_at: Date.now() + 900_000, gateway_url: FAKE_GATEWAY_URL, ai_gateway_url: db.current.aiGatewayUrl });
  }),
  http.get(`${LAKE}/serving/marts`, () => HttpResponse.json({ marts: db.current.marts })),
  http.post(`${LAKE}/serving/marts`, async ({ request }) => {
    const body = (await request.json()) as { name: string; source_table: string };
    if (db.current.marts.some((m) => m.name === body.name)) return error(409, "ALREADY_EXISTS", `mart ${body.name} exists`);
    const job = seedJob({ kind: "serve_copy", owner: caller.principal, created_at: Date.now() });
    const mart: Mart = {
      id: crypto.randomUUID(),
      name: body.name,
      workspace_id: TEST_WORKSPACE.id,
      source_table: body.source_table,
      source_table_id: crypto.randomUUID(),
      target_database: "ws_test",
      target_table: body.name,
      snapshot_id: 1,
      served_snapshot_id: null,
      last_job_id: job.id,
      created_by: caller.principal,
      created_at: Date.now(),
      refreshed_at: null,
    };
    db.current.marts.push(mart);
    return HttpResponse.json(mart, { status: 202 });
  }),
  http.post(`${LAKE}/serving/marts/:id/refresh`, ({ params }) => {
    const mart = db.current.marts.find((m) => m.id === params.id);
    if (!mart) return error(404, "NOT_FOUND", "no such mart");
    const job = seedJob({ kind: "serve_copy", owner: caller.principal, created_at: Date.now() });
    Object.assign(mart, { snapshot_id: mart.snapshot_id + 1, last_job_id: job.id });
    return HttpResponse.json(mart, { status: 202 });
  }),
];
