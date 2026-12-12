// MSW handlers for the phase-6 compute API (business-spec compute, ADR-027;
// openapi "Phase 6 - compute") plus the compute ACL.
// Its state hangs off db.current, so resetFakeMetastore resets it too.
// Enabled add-on engines and the account mode come from db.current.account.
import { http, HttpResponse } from "msw";
import type { Compute, ComputeHealth, CreateCompute, EngineInfo, EngineName, UpdateCompute } from "@/lib/api/endpoints/compute";
import type { PermissionsChange, PrivilegeAssignment } from "@/lib/api/types";
import { db, type FakeDb } from "./fake-db";
import { caller } from "./fake-metastore";

const LAKE = "*/api/1.0/lake";
const LADDER = ["CAN_USE", "CAN_MONITOR", "CAN_MANAGE", "IS_OWNER"];
const T0 = Date.UTC(2026, 11, 1);

/** Policy and quota of the fake account: max_workers per compute and concurrent workers in total. */
export const COMPUTE_POLICY = { maxWorkers: 8, quotaWorkers: 16 };

export type FakeComputeState = {
  computes: Compute[];
  /** Compute ACLs by compute id (IS_OWNER included, as the API returns it). */
  acls: Record<string, PrivilegeAssignment[]>;
  /** Whether workspace members (not only admins) may create compute. */
  membersMayCreate: boolean;
  /** Secrets issued per compute id, newest last. */
  secrets: Record<string, string[]>;
  /** createCompute request bodies, in order. */
  creates: CreateCompute[];
};

const states = new WeakMap<FakeDb, FakeComputeState>();

export function computeState(): FakeComputeState {
  let state = states.get(db.current);
  if (!state) {
    state = { computes: [], acls: {}, membersMayCreate: true, secrets: {}, creates: [] };
    states.set(db.current, state);
  }
  return state;
}

const ENGINES: Record<EngineName, EngineInfo> = {
  duckdb: { name: "duckdb", tier: "native", kinds: ["job_pool", "sql_warehouse"], run_modes: ["managed"], enforces_policies: true, version: "1.4.2" },
  spark: { name: "spark", tier: "add_on", kinds: ["job_pool"], run_modes: ["managed", "attached"], enforces_policies: false, version: null },
  trino: { name: "trino", tier: "add_on", kinds: ["sql_warehouse"], run_modes: ["managed", "attached"], enforces_policies: false, version: null },
};

function enabledEngines(): EngineInfo[] {
  const addOns = db.current.account.engines ?? [];
  return [ENGINES.duckdb, ...addOns.map((name) => ENGINES[name])];
}

function error(status: number, code: string, message: string) {
  return HttpResponse.json({ error_code: code, message: `${code}: ${message}` }, { status });
}

const isAdmin = () => db.current.accountAdmins.includes(caller.principal);

/**
 * The caller's highest level on a compute (Compute.caller_level): the ACL,
 * and for admins at least CAN_MANAGE (IS_OWNER only when they own it).
 */
function levelOf(id: string): Compute["caller_level"] {
  const levels = computeState().acls[id]?.find((a) => a.principal === caller.principal)?.privileges ?? [];
  const ranks = [...levels.map((level) => LADDER.indexOf(level)), isAdmin() ? LADDER.indexOf("CAN_MANAGE") : -1];
  const best = Math.max(...ranks);
  return best < 0 ? null : (LADDER[best] as Compute["caller_level"]);
}

function holds(id: string, wanted: string): boolean {
  const level = levelOf(id);
  return level !== null && level !== undefined && LADDER.indexOf(level) >= LADDER.indexOf(wanted);
}

/** A compute as the API returns it to the caller. */
function view(compute: Compute): Compute {
  return { ...compute, caller_level: levelOf(compute.id) };
}

function find(id: string): Compute | undefined {
  return computeState().computes.find((c) => c.id === id);
}

export function seedCompute(extra: Partial<Compute> = {}): Compute {
  const owner = extra.owner ?? "ann";
  const attached = extra.run_mode === "attached";
  const compute: Compute = {
    id: crypto.randomUUID(),
    name: `compute-${computeState().computes.length + 1}`,
    engine: "duckdb",
    kind: "job_pool",
    run_mode: "managed",
    placement: "classic",
    size: attached ? null : "Small",
    max_workers: 2,
    auto_stop_minutes: 30,
    state: "stopped",
    state_message: null,
    running_jobs: 0,
    queued_jobs: 0,
    principal: null,
    last_heartbeat_at: null,
    owner,
    created_at: T0,
    created_by: owner,
    ...extra,
  };
  if (compute.run_mode === "attached" && !compute.principal) compute.principal = `compute-${compute.name}`;
  computeState().computes.push(compute);
  computeState().acls[compute.id] = [{ principal: owner, privileges: ["IS_OWNER"] }];
  return compute;
}

/** Why createCompute is refused, in the order the contract lists the checks, or null. */
function createRefusal(body: CreateCompute) {
  const state = computeState();
  if (!state.membersMayCreate && !isAdmin()) return error(403, "PERMISSION_DENIED", "creating compute needs WORKSPACE_ADMIN");
  if (!body.name?.trim()) return error(400, "INVALID_PARAMETER_VALUE", "name is required");
  const engine = enabledEngines().find((e) => e.name === body.engine);
  if (!engine) return error(403, "PERMISSION_DENIED", `the ${body.engine} add-on is not enabled for this account`);
  if (!engine.kinds.includes(body.kind)) return error(400, "INVALID_PARAMETER_VALUE", `${body.engine} does not support kind ${body.kind}`);
  const mode = body.run_mode ?? "managed";
  if (mode === "managed" && body.engine !== "duckdb") {
    // ADR-028 default. FAILED_PRECONDITION is not in business-spec errors; sent as a 400.
    return HttpResponse.json({ error_code: "FAILED_PRECONDITION", message: `managed ${body.engine} is not available yet` }, { status: 400 });
  }
  if (!engine.run_modes.includes(mode)) return error(400, "INVALID_PARAMETER_VALUE", `${body.engine} does not run ${mode}`);
  if (body.placement === "serverless") {
    if (body.engine !== "duckdb") return error(400, "INVALID_PARAMETER_VALUE", "serverless runs DuckDB only");
    if (db.current.account.deployment_mode === "hybrid") return error(400, "INVALID_PARAMETER_VALUE", "serverless is not offered to hybrid accounts");
  }
  if ((body.max_workers ?? 1) > COMPUTE_POLICY.maxWorkers) {
    return error(400, "INVALID_PARAMETER_VALUE", `the compute policy allows at most ${COMPUTE_POLICY.maxWorkers} workers`);
  }
  const used = state.computes.reduce((sum, c) => sum + (c.run_mode === "managed" ? (c.max_workers ?? 1) : 0), 0);
  if (mode === "managed" && used + (body.max_workers ?? 1) > COMPUTE_POLICY.quotaWorkers) {
    return error(429, "RESOURCE_EXHAUSTED", `the account's quota allows ${COMPUTE_POLICY.quotaWorkers} concurrent workers`);
  }
  if (state.computes.some((c) => c.name === body.name)) return error(409, "ALREADY_EXISTS", `compute ${body.name} exists`);
  return null;
}

function create(body: CreateCompute): Compute {
  const attached = body.run_mode === "attached";
  return seedCompute({
    name: body.name,
    engine: body.engine,
    kind: body.kind,
    run_mode: body.run_mode ?? "managed",
    placement: body.placement ?? "classic",
    size: attached ? null : (body.size ?? "X-Small"),
    max_workers: body.max_workers ?? 1,
    auto_stop_minutes: body.auto_stop_minutes ?? 30,
    owner: caller.principal,
    created_by: caller.principal,
    created_at: Date.now(),
  });
}

function connectionOf(compute: Compute) {
  const base = "https://lake.example.test/api";
  const catalogs = db.current.catalogs.map((c) => c.name);
  const name = catalogs[0] ?? "lake";
  const clientId = `client-${compute.id.slice(0, 8)}`;
  const properties: Record<string, string> =
    compute.engine === "spark"
      ? {
          [`spark.sql.catalog.${name}`]: "org.apache.iceberg.spark.SparkCatalog",
          [`spark.sql.catalog.${name}.type`]: "rest",
          [`spark.sql.catalog.${name}.uri`]: `${base}/iceberg`,
          [`spark.sql.catalog.${name}.warehouse`]: name,
          [`spark.sql.catalog.${name}.credential`]: `${clientId}:<client-secret>`,
        }
      : {
          "connector.name": "iceberg",
          "iceberg.catalog.type": "rest",
          "iceberg.rest-catalog.uri": `${base}/iceberg`,
          "iceberg.rest-catalog.warehouse": name,
          "iceberg.rest-catalog.oauth2.credential": `${clientId}:<client-secret>`,
        };
  return {
    engine: compute.engine as "spark" | "trino",
    principal: compute.principal ?? `compute-${compute.name}`,
    client_id: clientId,
    uc_url: `${base}/2.1/unity-catalog`,
    iceberg_rest_url: `${base}/iceberg`,
    catalogs,
    properties,
  };
}

/** Health derived from the compute record. */
function healthOf(compute: Compute): ComputeHealth {
  const at = compute.created_at;
  return {
    compute_id: compute.id,
    state: compute.state,
    timeline: [{ at, state: "stopped", message: "created" }, ...(compute.state === "stopped" ? [] : [{ at: at + 60_000, state: compute.state, message: compute.state_message ?? null }])],
    running_jobs: compute.running_jobs ?? 0,
    queued_jobs: compute.queued_jobs ?? 0,
    failures: compute.state === "error" ? 1 : 0,
    restarts: 0,
    agents: compute.run_mode === "managed" ? [{ id: "agent-1", last_heartbeat_at: compute.last_heartbeat_at ?? null, connected: true }] : [],
  };
}

function setState(compute: Compute, next: Compute["state"]) {
  compute.state = next;
  return HttpResponse.json(view(compute));
}

const aclHandlers = [
  http.get(`${LAKE}/computes/:id/permissions`, ({ params }) => {
    const id = String(params.id);
    if (!find(id)) return error(404, "NOT_FOUND", "no such compute");
    if (!holds(id, "CAN_MANAGE")) return error(403, "PERMISSION_DENIED", "you need CAN_MANAGE");
    return HttpResponse.json({ privilege_assignments: computeState().acls[id] ?? [] });
  }),
  http.patch(`${LAKE}/computes/:id/permissions`, async ({ params, request }) => {
    const id = String(params.id);
    if (!holds(id, "CAN_MANAGE")) return error(403, "PERMISSION_DENIED", "you need CAN_MANAGE");
    const { changes } = (await request.json()) as { changes: PermissionsChange[] };
    if (changes.some((c) => c.add?.includes("IS_OWNER"))) return error(400, "INVALID_PARAMETER_VALUE", "IS_OWNER cannot be granted");
    const list = computeState().acls[id] ?? [];
    for (const change of changes) {
      const entry = list.find((g) => g.principal === change.principal) ?? { principal: change.principal, privileges: [] };
      if (!list.includes(entry)) list.push(entry);
      entry.privileges = [...new Set([...entry.privileges, ...(change.add ?? [])])].filter((p) => !change.remove?.includes(p));
    }
    computeState().acls[id] = list.filter((g) => g.privileges.length > 0);
    return HttpResponse.json({ privilege_assignments: computeState().acls[id] });
  }),
];

export const fakeComputeHandlers = [
  http.get(`${LAKE}/engines`, () => HttpResponse.json({ engines: enabledEngines() })),
  http.get(`${LAKE}/computes`, ({ request }) => {
    const query = new URL(request.url).searchParams;
    const computes = computeState().computes.filter(
      (c) => holds(c.id, "CAN_USE") && (!query.get("engine") || c.engine === query.get("engine")) && (!query.get("kind") || c.kind === query.get("kind")),
    );
    return HttpResponse.json({ computes: computes.map(view) });
  }),
  http.post(`${LAKE}/computes`, async ({ request }) => {
    const body = (await request.json()) as CreateCompute;
    computeState().creates.push(body);
    return createRefusal(body) ?? HttpResponse.json(view(create(body)), { status: 201 });
  }),
  http.get(`${LAKE}/computes/:id/connection`, ({ params }) => {
    const compute = find(String(params.id));
    if (!compute) return error(404, "NOT_FOUND", "no such compute");
    if (!holds(compute.id, "CAN_MANAGE")) return error(403, "PERMISSION_DENIED", "you need CAN_MANAGE");
    if (compute.run_mode !== "attached") return error(400, "INVALID_PARAMETER_VALUE", "only attached computes have connection settings");
    return HttpResponse.json(connectionOf(compute));
  }),
  http.post(`${LAKE}/computes/:id/secret`, ({ params }) => {
    const compute = find(String(params.id));
    if (!compute) return error(404, "NOT_FOUND", "no such compute");
    if (!holds(compute.id, "IS_OWNER")) return error(403, "PERMISSION_DENIED", "only the owner may rotate the secret");
    const secret = `secret-${crypto.randomUUID()}`;
    (computeState().secrets[compute.id] ??= []).push(secret);
    return HttpResponse.json({ client_id: connectionOf(compute).client_id, client_secret: secret });
  }),
  http.post(`${LAKE}/computes/:id/start`, ({ params }) => {
    const compute = find(String(params.id));
    if (!compute) return error(404, "NOT_FOUND", "no such compute");
    if (!holds(compute.id, "CAN_MANAGE")) return error(403, "PERMISSION_DENIED", "you need CAN_MANAGE");
    if (compute.run_mode === "attached") return error(400, "INVALID_PARAMETER_VALUE", "attached computes have no start");
    return setState(compute, compute.state === "running" ? "running" : "starting");
  }),
  http.post(`${LAKE}/computes/:id/stop`, ({ params }) => {
    const compute = find(String(params.id));
    if (!compute) return error(404, "NOT_FOUND", "no such compute");
    if (!holds(compute.id, "CAN_MANAGE")) return error(403, "PERMISSION_DENIED", "you need CAN_MANAGE");
    return setState(compute, compute.state === "stopped" ? "stopped" : "stopping");
  }),
  ...aclHandlers,
  http.get(`${LAKE}/computes/:id/health`, ({ params }) => {
    const compute = find(String(params.id));
    if (!compute) return error(404, "NOT_FOUND", "no such compute");
    if (!holds(compute.id, "CAN_MONITOR")) return error(403, "PERMISSION_DENIED", "you need CAN_MONITOR");
    return HttpResponse.json(healthOf(compute));
  }),
  http.get(`${LAKE}/computes/:id`, ({ params }) => {
    const compute = find(String(params.id));
    if (!compute) return error(404, "NOT_FOUND", "no such compute");
    if (!holds(compute.id, "CAN_USE")) return error(403, "PERMISSION_DENIED", "you need CAN_USE");
    return HttpResponse.json(view(compute));
  }),
  http.patch(`${LAKE}/computes/:id`, async ({ params, request }) => {
    const compute = find(String(params.id));
    if (!compute) return error(404, "NOT_FOUND", "no such compute");
    if (!holds(compute.id, "CAN_MANAGE")) return error(403, "PERMISSION_DENIED", "you need CAN_MANAGE");
    const body = (await request.json()) as UpdateCompute;
    if ((body.max_workers ?? 0) > COMPUTE_POLICY.maxWorkers) {
      return error(400, "INVALID_PARAMETER_VALUE", `the compute policy allows at most ${COMPUTE_POLICY.maxWorkers} workers`);
    }
    Object.assign(compute, body);
    return HttpResponse.json(view(compute));
  }),
  http.delete(`${LAKE}/computes/:id`, ({ params }) => {
    const compute = find(String(params.id));
    if (!compute) return error(404, "NOT_FOUND", "no such compute");
    if (!holds(compute.id, "IS_OWNER")) return error(403, "PERMISSION_DENIED", "only the owner may delete the compute");
    if ((compute.running_jobs ?? 0) > 0) return error(400, "INVALID_PARAMETER_VALUE", "the compute is running a job");
    const state = computeState();
    state.computes = state.computes.filter((c) => c !== compute);
    return new HttpResponse(null, { status: 204 });
  }),
];
