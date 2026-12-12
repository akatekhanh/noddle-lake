// A fake query gateway for SQL warehouse statements (openapi "Phase 8":
// executeStatement, getStatement, cancelStatement). Warehouses are computes
// of kind sql_warehouse seeded with seedWarehouse (fake-compute's store, so
// listComputes?kind=sql_warehouse sees them and its ACL decides CAN_USE).
// Tests script the next statement through `warehouse.next`: how many polls
// it stays running, then its result or error. Its state hangs off
// db.current, so resetFakeMetastore resets it too.
import { http, HttpResponse } from "msw";
import type { Compute } from "@/lib/api/endpoints/compute";
import type { ExecuteStatement, Statement } from "@/lib/api/endpoints/warehouse";
import { computeState, seedCompute } from "./fake-compute";
import { db, type FakeDb } from "./fake-db";
import { caller } from "./fake-metastore";
import { FAKE_GATEWAY_URL } from "./fake-serving";

const GATEWAY = `${FAKE_GATEWAY_URL}/api/1.0/lake`;
const LADDER = ["CAN_USE", "CAN_MONITOR", "CAN_MANAGE", "IS_OWNER"];

export type ScriptedStatement = {
  /** getStatement calls that still answer running (pending while the warehouse starts). */
  polls?: number;
  result?: Pick<Statement, "columns" | "rows" | "row_count" | "truncated" | "duration_ms" | "bytes_read" | "tables">;
  error?: { error_code: string; message: string };
};

type Stored = { statement: Statement; author: string; remaining: number; script: ScriptedStatement };

export type FakeWarehouseState = {
  /** Script of the next executeStatement; reset to the default after use. */
  next: ScriptedStatement | null;
  statements: Record<string, Stored>;
  /** executeStatement request bodies, in order. */
  executes: ExecuteStatement[];
  /** getStatement and cancelStatement calls, in order. */
  polls: string[];
  cancels: string[];
  /** Data tokens seen on gateway calls (statements and credentials). */
  tokens: string[];
};

const states = new WeakMap<FakeDb, FakeWarehouseState>();

export function warehouseState(): FakeWarehouseState {
  let state = states.get(db.current);
  if (!state) {
    state = { next: null, statements: {}, executes: [], polls: [], cancels: [], tokens: [] };
    states.set(db.current, state);
  }
  return state;
}

export const DEFAULT_RESULT: NonNullable<ScriptedStatement["result"]> = {
  columns: [
    { name: "id", type: "BIGINT" },
    { name: "region", type: "VARCHAR" },
  ],
  rows: [
    [1, "eu"],
    [2, null],
  ],
  row_count: 2,
  truncated: false,
  duration_ms: 120,
  bytes_read: 2048,
  tables: ["sales.raw.orders"],
};

/** A SQL warehouse the test caller (ann) owns unless `owner` says otherwise. */
export function seedWarehouse(extra: Partial<Compute> = {}): Compute {
  return seedCompute({ kind: "sql_warehouse", state: "running", name: "analytics", ...extra });
}

function error(status: number, code: string, message: string) {
  return HttpResponse.json({ error_code: code, message: `${code}: ${message}` }, { status });
}

/** Whether the caller holds `wanted` on a compute (account admins hold everything). */
export function holdsOnCompute(id: string, wanted: string): boolean {
  if (db.current.accountAdmins.includes(caller.principal)) return true;
  const levels = computeState().acls[id]?.find((a) => a.principal === caller.principal)?.privileges ?? [];
  return levels.some((level) => LADDER.indexOf(level) >= LADDER.indexOf(wanted));
}

/** The data token of a gateway request, or a 401 response. */
export function checkToken(request: Request): Response | null {
  const token = request.headers.get("authorization")?.replace(/^Bearer /, "") ?? null;
  if (token) warehouseState().tokens.push(token);
  if (!token || !db.current.dataTokens.includes(token)) return error(401, "UNAUTHENTICATED", "bad data token");
  return null;
}

function warehouseOf(id: string): Compute | undefined {
  return computeState().computes.find((c) => c.id === id && c.kind === "sql_warehouse");
}

/** One step of a statement: a poll moves it towards its scripted end. */
function advance(stored: Stored): Statement {
  const { statement, script } = stored;
  if (statement.status !== "pending" && statement.status !== "running") return statement;
  if (stored.remaining > 0) {
    stored.remaining -= 1;
    return statement;
  }
  const warehouse = warehouseOf(statement.warehouse_id);
  if (warehouse && warehouse.state === "starting") warehouse.state = "running";
  if (script.error) Object.assign(statement, { status: "failed", error: script.error, duration_ms: 40 });
  else Object.assign(statement, { status: "succeeded", error: null, ...(script.result ?? DEFAULT_RESULT) });
  return statement;
}

function visible(stored: Stored): boolean {
  return stored.author === caller.principal || holdsOnCompute(stored.statement.warehouse_id, "CAN_MONITOR");
}

export const fakeWarehouseHandlers = [
  http.post(`${GATEWAY}/statements`, async ({ request }) => {
    const refused = checkToken(request);
    if (refused) return refused;
    const body = (await request.json()) as ExecuteStatement;
    const state = warehouseState();
    state.executes.push(body);
    const warehouse = warehouseOf(body.warehouse_id);
    if (!warehouse) return error(404, "NOT_FOUND", "no such warehouse");
    if (!holdsOnCompute(warehouse.id, "CAN_USE")) return error(403, "PERMISSION_DENIED", "you need CAN_USE on the warehouse");
    if (/^\s*(insert|update|delete|merge|create|drop)\b/i.test(body.statement)) {
      return error(400, "INVALID_PARAMETER_VALUE", "statements that write run as a job");
    }
    const script = state.next ?? {};
    state.next = null;
    const cold = warehouse.state === "stopped" || warehouse.state === "starting";
    if (warehouse.state === "stopped") warehouse.state = "starting";
    const statement: Statement = { statement_id: crypto.randomUUID(), warehouse_id: warehouse.id, status: cold ? "pending" : "running" };
    const stored: Stored = { statement, author: caller.principal, remaining: script.polls ?? 0, script };
    state.statements[statement.statement_id] = stored;
    // Finished within wait_seconds unless scripted to keep running.
    return HttpResponse.json({ ...(stored.remaining > 0 || cold ? statement : advance(stored)) });
  }),
  http.get(`${GATEWAY}/statements/:id`, ({ request, params }) => {
    const refused = checkToken(request);
    if (refused) return refused;
    const stored = warehouseState().statements[String(params.id)];
    warehouseState().polls.push(String(params.id));
    if (!stored) return error(404, "NOT_FOUND", "no such statement");
    if (!visible(stored)) return error(403, "PERMISSION_DENIED", "only the author or CAN_MONITOR holders may read it");
    return HttpResponse.json({ ...advance(stored) });
  }),
  http.post(`${GATEWAY}/statements/:id/cancel`, ({ request, params }) => {
    const refused = checkToken(request);
    if (refused) return refused;
    const stored = warehouseState().statements[String(params.id)];
    warehouseState().cancels.push(String(params.id));
    if (!stored) return error(404, "NOT_FOUND", "no such statement");
    if (stored.statement.status === "pending" || stored.statement.status === "running") {
      Object.assign(stored.statement, { status: "cancelled", duration_ms: 300 });
    }
    return HttpResponse.json({ ...stored.statement });
  }),
];
