// MSW handlers for the oltp API over the fake db: instances (with their
// provisioning job), synced tables, change feeds and the instance ACL. Every
// write queues a pending job in db.current.jobs, readable through the fake
// jobs API; tests move it along by editing that job.
import { http, HttpResponse } from "msw";
import type { ChangeFeed, CreateChangeFeed, CreateSyncedTable, DatabaseInstance, Job, PermissionsChange, SyncedTable } from "@/lib/api/types";
import type { DatabaseBackup } from "@/lib/api/endpoints/oltp";
import { db, seedJob, type FakeDb } from "./fake-db";
import { caller } from "./fake-metastore";
import { FAKE_GATEWAY_URL } from "./fake-serving";
import { checkToken } from "./fake-warehouse";

const LAKE = "*/api/1.0/lake";
const LADDER = ["CAN_USE", "CAN_MANAGE", "IS_OWNER"];

function error(status: number, code: string, message: string) {
  return HttpResponse.json({ error_code: code, message: `${code}: ${message}` }, { status });
}

function holds(instance: string, wanted: string): boolean {
  const levels = db.current.instanceAcls[instance]?.find((a) => a.principal === caller.principal)?.privileges ?? [];
  return levels.some((level) => LADDER.indexOf(level) >= LADDER.indexOf(wanted));
}

function instanceNamed(name: string): DatabaseInstance | undefined {
  return db.current.instances.find((i) => i.name === name);
}

function queue(kind: Job["kind"]): Job {
  return seedJob({ kind, owner: caller.principal, run_as: caller.principal, created_at: Date.now() });
}

function tableId(fullName: string): string | undefined {
  return db.current.tables.find((t) => `${t.catalog_name}.${t.schema_name}.${t.name}` === fullName)?.table_id;
}

export const fakeOltpHandlers = [
  http.get(`${LAKE}/database-instances`, () =>
    HttpResponse.json({ database_instances: db.current.instances.filter((i) => holds(i.name, "CAN_USE")) }),
  ),
  http.post(`${LAKE}/database-instances`, async ({ request }) => {
    const { name } = (await request.json()) as { name: string };
    if (instanceNamed(name)) return error(409, "ALREADY_EXISTS", `instance ${name} exists`);
    const id = crypto.randomUUID();
    const instance: DatabaseInstance = {
      id,
      name,
      workspace_id: db.current.workspaces[0]!.id,
      owner: caller.principal,
      state: "PROVISIONING",
      database: `db_${id.replaceAll("-", "")}`,
      last_job_id: queue("oltp_provision").id,
      created_at: Date.now(),
    };
    db.current.instances.push(instance);
    db.current.instanceAcls[name] = [{ principal: caller.principal, privileges: ["IS_OWNER"] }];
    return HttpResponse.json(instance, { status: 202 });
  }),
  http.delete(`${LAKE}/database-instances/:name`, ({ params }) => {
    const name = String(params.name);
    const instance = instanceNamed(name);
    if (!instance) return error(404, "NOT_FOUND", "no such instance");
    if (!holds(name, "IS_OWNER")) return error(403, "PERMISSION_DENIED", "only the owner may delete the instance");
    const busy = [...db.current.syncedTables, ...db.current.changeFeeds].some((x) => x.instance_id === instance.id);
    if (busy) return error(400, "INVALID_PARAMETER_VALUE", "the instance still has synced tables or change feeds");
    db.current.instances = db.current.instances.filter((i) => i !== instance);
    return HttpResponse.json({});
  }),
  http.get(`${LAKE}/database-instances/:name/permissions`, ({ params }) => {
    const name = String(params.name);
    if (!holds(name, "CAN_MANAGE")) return error(403, "PERMISSION_DENIED", "you need CAN_MANAGE");
    return HttpResponse.json({ privilege_assignments: db.current.instanceAcls[name] ?? [] });
  }),
  http.patch(`${LAKE}/database-instances/:name/permissions`, async ({ params, request }) => {
    const name = String(params.name);
    if (!holds(name, "CAN_MANAGE")) return error(403, "PERMISSION_DENIED", "you need CAN_MANAGE");
    const { changes } = (await request.json()) as { changes: PermissionsChange[] };
    if (changes.some((c) => c.add?.includes("IS_OWNER"))) return error(400, "INVALID_PARAMETER_VALUE", "IS_OWNER cannot be granted");
    const list = db.current.instanceAcls[name] ?? [];
    for (const change of changes) {
      const entry = list.find((g) => g.principal === change.principal) ?? { principal: change.principal, privileges: [] };
      if (!list.includes(entry)) list.push(entry);
      entry.privileges = [...new Set([...entry.privileges, ...(change.add ?? [])])].filter((p) => !change.remove?.includes(p));
    }
    db.current.instanceAcls[name] = list.filter((g) => g.privileges.length > 0);
    return HttpResponse.json({ privilege_assignments: db.current.instanceAcls[name] });
  }),
  http.get(`${LAKE}/synced-tables`, ({ request }) => {
    const instance = instanceNamed(new URL(request.url).searchParams.get("database_instance") ?? "");
    if (!instance) return error(404, "NOT_FOUND", "no such instance");
    return HttpResponse.json({ synced_tables: db.current.syncedTables.filter((t) => t.instance_id === instance.id) });
  }),
  http.post(`${LAKE}/synced-tables`, async ({ request }) => {
    const body = (await request.json()) as CreateSyncedTable;
    const instance = instanceNamed(body.database_instance);
    if (!instance) return error(404, "NOT_FOUND", "no such instance");
    const sourceId = tableId(body.source_table);
    if (!sourceId) return error(404, "NOT_FOUND", "no such table");
    if (db.current.policies[body.source_table]?.row_filter) {
      return error(403, "PERMISSION_DENIED", "a table with a row filter or column mask cannot be synced");
    }
    const table: SyncedTable = {
      id: crypto.randomUUID(),
      instance_id: instance.id,
      source_table: body.source_table,
      source_table_id: sourceId,
      target_table: body.target_table,
      mode: body.mode ?? "SNAPSHOT",
      snapshot_id: 1,
      synced_snapshot_id: null,
      last_job_id: queue("sync_table").id,
      created_by: caller.principal,
      created_at: Date.now(),
      synced_at: null,
    };
    db.current.syncedTables.push(table);
    return HttpResponse.json(table, { status: 202 });
  }),
  http.post(`${LAKE}/synced-tables/:id/refresh`, ({ params }) => {
    const table = db.current.syncedTables.find((t) => t.id === params.id);
    if (!table) return error(404, "NOT_FOUND", "no such synced table");
    if (table.mode !== "TRIGGERED") return error(400, "INVALID_PARAMETER_VALUE", "only triggered synced tables refresh");
    Object.assign(table, { snapshot_id: table.snapshot_id + 1, last_job_id: queue("sync_table").id });
    return HttpResponse.json(table, { status: 202 });
  }),
  http.delete(`${LAKE}/synced-tables/:id`, ({ params }) => {
    if (!db.current.syncedTables.some((t) => t.id === params.id)) return error(404, "NOT_FOUND", "no such synced table");
    db.current.syncedTables = db.current.syncedTables.filter((t) => t.id !== params.id);
    return HttpResponse.json({ cleanup_job_id: queue("sync_table").id });
  }),
  http.get(`${LAKE}/change-feeds`, ({ request }) => {
    const instance = instanceNamed(new URL(request.url).searchParams.get("database_instance") ?? "");
    if (!instance) return error(404, "NOT_FOUND", "no such instance");
    return HttpResponse.json({ change_feeds: db.current.changeFeeds.filter((f) => f.instance_id === instance.id) });
  }),
  http.post(`${LAKE}/change-feeds`, async ({ request }) => {
    const body = (await request.json()) as CreateChangeFeed;
    const instance = instanceNamed(body.database_instance);
    if (!instance) return error(404, "NOT_FOUND", "no such instance");
    const targetId = tableId(body.target_table);
    if (!targetId) return error(404, "NOT_FOUND", "no such table");
    const feed: ChangeFeed = {
      id: crypto.randomUUID(),
      instance_id: instance.id,
      source_table: body.source_table.includes(".") ? body.source_table : `public.${body.source_table}`,
      target_table: body.target_table,
      target_table_id: targetId,
      slot_name: `lake_feed_${db.current.changeFeeds.length + 1}`,
      applied_lsn: null,
      last_job_id: queue("change_feed").id,
      created_by: caller.principal,
      created_at: Date.now(),
    };
    db.current.changeFeeds.push(feed);
    return HttpResponse.json(feed, { status: 202 });
  }),
  http.post(`${LAKE}/change-feeds/:id/refresh`, ({ params }) => {
    const feed = db.current.changeFeeds.find((f) => f.id === params.id);
    if (!feed) return error(404, "NOT_FOUND", "no such change feed");
    feed.last_job_id = queue("change_feed").id;
    return HttpResponse.json(feed, { status: 202 });
  }),
  http.delete(`${LAKE}/change-feeds/:id`, ({ params }) => {
    if (!db.current.changeFeeds.some((f) => f.id === params.id)) return error(404, "NOT_FOUND", "no such change feed");
    db.current.changeFeeds = db.current.changeFeeds.filter((f) => f.id !== params.id);
    return HttpResponse.json({ cleanup_job_id: queue("change_feed").id });
  }),
];

// Phase 8 (openapi "Phase 8"): stop / start with capacity, backups, and
// short-lived Postgres logins from the fake query gateway. Kept apart from
// the handlers above; state hangs off db.current like the rest.
export type FakeOltpDailyState = {
  backups: Record<string, DatabaseBackup[]>;
  /** setDatabaseInstanceState bodies by instance name, in order. */
  stateChanges: { name: string; state: string; capacity?: string }[];
  /** Logins issued, in order (instance name and expiry). */
  credentials: { name: string; expires_at: number }[];
  /** Lifetime of a new login. */
  credentialTtlMs: number;
};

const dailyStates = new WeakMap<FakeDb, FakeOltpDailyState>();

export function oltpDailyState(): FakeOltpDailyState {
  let state = dailyStates.get(db.current);
  if (!state) {
    state = { backups: {}, stateChanges: [], credentials: [], credentialTtlMs: 3_600_000 };
    dailyStates.set(db.current, state);
  }
  return state;
}

export function seedBackup(instance: string, extra: Partial<DatabaseBackup> = {}): DatabaseBackup {
  const backup: DatabaseBackup = {
    backup_id: crypto.randomUUID(),
    state: "succeeded",
    kind: "scheduled",
    size_bytes: 5 * 1024 * 1024,
    created_at: Date.UTC(2026, 11, 1),
    expires_at: Date.UTC(2026, 11, 8),
    ...extra,
  };
  (oltpDailyState().backups[instance] ??= []).push(backup);
  return backup;
}

export const fakeOltpDailyHandlers = [
  http.post(`${LAKE}/database-instances/:name/state`, async ({ params, request }) => {
    const name = String(params.name);
    const instance = instanceNamed(name);
    if (!instance) return error(404, "NOT_FOUND", "no such instance");
    if (!holds(name, "CAN_MANAGE")) return error(403, "PERMISSION_DENIED", "you need CAN_MANAGE");
    const body = (await request.json()) as { state: "running" | "stopped"; capacity?: DatabaseInstance["capacity"] };
    oltpDailyState().stateChanges.push({ name, ...body });
    const next: DatabaseInstance = instance;
    next.state = body.state === "stopped" ? "STOPPED" : "AVAILABLE";
    if (body.state === "running" && body.capacity) next.capacity = body.capacity;
    return HttpResponse.json(next);
  }),
  http.get(`${LAKE}/database-instances/:name/backups`, ({ params }) => {
    const name = String(params.name);
    if (!instanceNamed(name)) return error(404, "NOT_FOUND", "no such instance");
    if (!holds(name, "CAN_USE")) return error(403, "PERMISSION_DENIED", "you need CAN_USE");
    const backups = [...(oltpDailyState().backups[name] ?? [])].sort((a, b) => b.created_at - a.created_at);
    return HttpResponse.json({ backups });
  }),
  http.post(`${LAKE}/database-instances/:name/backups`, ({ params }) => {
    const name = String(params.name);
    if (!instanceNamed(name)) return error(404, "NOT_FOUND", "no such instance");
    if (!holds(name, "CAN_MANAGE")) return error(403, "PERMISSION_DENIED", "you need CAN_MANAGE");
    const backup = seedBackup(name, { kind: "manual", state: "running", size_bytes: null, created_at: Date.now(), expires_at: null });
    return HttpResponse.json(backup);
  }),
  http.post(`${FAKE_GATEWAY_URL}/api/1.0/lake/database-instances/:name/credentials`, ({ params, request }) => {
    const refused = checkToken(request);
    if (refused) return refused;
    const name = String(params.name);
    const instance = instanceNamed(name);
    if (!instance) return error(404, "NOT_FOUND", "no such instance");
    if (!holds(name, "CAN_USE")) return error(403, "PERMISSION_DENIED", "you need CAN_USE");
    if ((instance.state as string) === "STOPPED") return error(400, "INVALID_PARAMETER_VALUE", "the instance is stopped");
    const expires_at = Date.now() + oltpDailyState().credentialTtlMs;
    oltpDailyState().credentials.push({ name, expires_at });
    return HttpResponse.json({
      host: "pg.data-plane.test",
      port: 5432,
      database: instance.database,
      username: `lake_${caller.principal}`,
      password: `pw-${oltpDailyState().credentials.length}`,
      expires_at,
    });
  }),
];
