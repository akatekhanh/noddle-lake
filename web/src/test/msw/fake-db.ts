// State of the in-memory metastore used by component tests. Tests seed it
// with the helpers below; it is reset after every test.
import type {
  CatalogInfo,
  ChangeFeed,
  DatabaseInstance,
  DataPlanes,
  EffectivePrivilege,
  Job,
  Mart,
  PrivilegeAssignment,
  SchemaInfo,
  SyncedTable,
  TableInfo,
  TablePolicies,
  Workspace,
  WorkspaceBinding,
  WorkspaceMember,
} from "@/lib/api/types";

export type FakeDb = {
  catalogs: CatalogInfo[];
  schemas: SchemaInfo[];
  tables: TableInfo[];
  /** Keyed by `${type}:${fullName}`. */
  grants: Record<string, PrivilegeAssignment[]>;
  policies: Record<string, TablePolicies>;
  workspaces: Workspace[];
  bindings: Record<string, WorkspaceBinding[]>;
  groups: string[];
  /** Account admins (getCurrentPrincipal account_admin; account calls need it). */
  accountAdmins: string[];
  jobs: Job[];
  /** Job ACLs by job id (IS_OWNER included, as the API returns it). */
  jobAcls: Record<string, PrivilegeAssignment[]>;
  marts: Mart[];
  /** Data tokens minted (createDataToken), newest last. */
  dataTokens: string[];
  /** X-Lake-Workspace header of every request, in order. */
  requests: { path: string; workspace: string | null }[];
  /** Explicit member rows by workspace id (absent: the caller as WORKSPACE_ADMIN). */
  members: Record<string, WorkspaceMember[]>;
  /** Stable SCIM ids and members of `groups`, by group name. */
  groupIds: Record<string, string>;
  groupMembers: Record<string, string[]>;
  /** Overrides of the derived effective privileges, keyed `${type}:${fullName}:${principal}`. */
  effective: Record<string, EffectivePrivilege[]>;
  dataPlanes: DataPlanes;
  instances: DatabaseInstance[];
  /** Database instance ACLs by instance name (IS_OWNER included). */
  instanceAcls: Record<string, PrivilegeAssignment[]>;
  syncedTables: SyncedTable[];
  changeFeeds: ChangeFeed[];
};

export const TEST_WORKSPACE: Workspace = { id: "00000000-0000-4000-8000-000000000001", name: "default", created_at: 0, created_by: "system" };

export function emptyDb(): FakeDb {
  return {
    catalogs: [],
    schemas: [],
    tables: [],
    grants: {},
    policies: {},
    workspaces: [TEST_WORKSPACE],
    accountAdmins: ["root"],
    requests: [],
    bindings: {},
    groups: ["analysts"],
    jobs: [],
    jobAcls: {},
    marts: [],
    dataTokens: [],
    members: {},
    groupIds: {},
    groupMembers: {},
    effective: {},
    dataPlanes: { deployment_mode: "saas", agents: [] },
    instances: [],
    instanceAcls: {},
    syncedTables: [],
    changeFeeds: [],
  };
}

export const db: { current: FakeDb } = { current: emptyDb() };

const T0 = Date.UTC(2026, 11, 1);

export function seedCatalog(name: string, owner = "ann", extra: Partial<CatalogInfo> = {}): CatalogInfo {
  const catalog: CatalogInfo = { id: crypto.randomUUID(), name, owner, created_at: T0, created_by: owner, isolation_mode: "OPEN", properties: {}, ...extra };
  db.current.catalogs.push(catalog);
  return catalog;
}

export function seedSchema(catalog: string, name: string, owner = "ann"): SchemaInfo {
  const schema: SchemaInfo = { schema_id: crypto.randomUUID(), name, catalog_name: catalog, full_name: `${catalog}.${name}`, owner, created_at: T0 };
  db.current.schemas.push(schema);
  return schema;
}

export function seedTable(catalog: string, schema: string, name: string, owner = "ann"): TableInfo {
  const table: TableInfo = {
    table_id: crypto.randomUUID(),
    name,
    catalog_name: catalog,
    schema_name: schema,
    table_type: "MANAGED",
    data_source_format: "ICEBERG",
    owner,
    created_at: T0,
    columns: [
      { name: "id", type_text: "long", type_name: "LONG", position: 0, nullable: false },
      { name: "region", type_text: "string", type_name: "STRING", position: 1, nullable: true, comment: "Sales region code" },
      { name: "email", type_text: "string", type_name: "STRING", position: 2, nullable: true },
    ],
  };
  db.current.tables.push(table);
  return table;
}

export function seedJob(extra: Partial<Job> = {}): Job {
  const owner = extra.owner ?? "ann";
  const job: Job = {
    id: crypto.randomUUID(),
    workspace_id: TEST_WORKSPACE.id,
    kind: "sql",
    status: "pending",
    owner,
    run_as: owner,
    attempt: 0,
    max_attempts: 3,
    claimed_by: null,
    lease_expires_at: null,
    error: null,
    result: null,
    created_at: T0,
    finished_at: null,
    // The fake jobs API derives caller_level per request (fake-jobs.ts).
    payload: {},
    caller_level: null,
    ...extra,
  };
  db.current.jobs.push(job);
  db.current.jobAcls[job.id] = [{ principal: owner, privileges: ["IS_OWNER"] }];
  return job;
}

export function seedMart(name: string, sourceTable: string, extra: Partial<Mart> = {}): Mart {
  const job = seedJob({ kind: "serve_copy", status: "succeeded", attempt: 1, finished_at: T0 + 5000 });
  const mart: Mart = {
    id: crypto.randomUUID(),
    name,
    workspace_id: TEST_WORKSPACE.id,
    source_table: sourceTable,
    source_table_id: crypto.randomUUID(),
    target_database: `ws_${TEST_WORKSPACE.id.replaceAll("-", "")}`,
    target_table: name,
    snapshot_id: 7,
    served_snapshot_id: 7,
    last_job_id: job.id,
    created_by: "ann",
    created_at: T0,
    refreshed_at: null,
    ...extra,
  };
  db.current.marts.push(mart);
  return mart;
}

export function seedInstance(name: string, extra: Partial<DatabaseInstance> = {}): DatabaseInstance {
  const owner = extra.owner ?? "ann";
  const job = seedJob({ kind: "oltp_provision", status: "succeeded", attempt: 1, finished_at: T0 + 1000, owner });
  const id = crypto.randomUUID();
  const instance: DatabaseInstance = {
    id,
    name,
    workspace_id: TEST_WORKSPACE.id,
    owner,
    state: "AVAILABLE",
    database: `db_${id.replaceAll("-", "")}`,
    last_job_id: job.id,
    created_at: T0,
    ...extra,
  };
  db.current.instances.push(instance);
  db.current.instanceAcls[name] = [{ principal: owner, privileges: ["IS_OWNER"] }];
  return instance;
}
