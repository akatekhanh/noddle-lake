// State of the in-memory metastore used by component tests. Tests seed it
// with the helpers below; it is reset after every test.
import type {
  Account,
  AuditEvent,
  CatalogInfo,
  ChangeFeed,
  DatabaseInstance,
  DataPlaneRegistration,
  DataPlanes,
  EffectivePrivilege,
  Job,
  MetastoreInfo,
  Mart,
  PrivilegeAssignment,
  ProductId,
  SchemaInfo,
  SyncedTable,
  SystemTables,
  TableInfo,
  TablePolicies,
  Workspace,
  WorkspaceBinding,
  WorkspaceMember,
} from "@/lib/api/types";

/** Where the fake query gateway answers (DataToken.gateway_url of fake tokens). */
export const FAKE_GATEWAY_URL = "http://gateway.test";
/** Where the fake AI gateway answers (DataToken.ai_gateway_url of fake tokens). */
export const FAKE_AI_GATEWAY_URL = "http://ai-gateway.test";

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
  /** DataToken.ai_gateway_url of minted tokens (null: the workspace has no ai product). */
  aiGatewayUrl: string | null;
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
  /** Audit events in any order; the fake API lists them newest first. */
  auditEvents: AuditEvent[];
  /** Query strings of every audit listing call, in order. */
  auditQueries: URLSearchParams[];
  systemTables: SystemTables;
  /** Platform console: every account (listAccounts, createAccount, updateAccount). */
  accounts: Account[];
  /** Callers the fake platform API accepts (platformCaller.principal must be one). */
  platformAdmins: string[];
  /** The calling account (getAccountSummary); its usage is derived from `workspaces`. */
  account: Account;
  /** Workspaces created in the last 24 hours (quota workspace_creations_per_day). */
  workspacesCreatedLast24h: number;
  /** createWorkspace request bodies, in order. */
  workspaceCreates: { name: string; data_plane_id?: string }[];
  /** The account's data planes with their registered agents. */
  dataPlaneRegistrations: DataPlaneRegistration[];
  /** The account's metastores; `workspaces` of each is derived from the fake workspaces. */
  metastores: MetastoreInfo[];
  /** Products of every workspace in getCurrentPrincipal (absent: a pre-phase-5 server, lakehouse only). */
  products: ProductId[] | undefined;
};

const T0 = Date.UTC(2026, 11, 1);

/** The calling account of the account console in tests: saas, default quotas. */
export function testAccount(extra: Partial<Account> = {}): Account {
  return {
    id: "00000000-0000-4000-8000-0000000000ac",
    name: "dev",
    display_name: "Development account",
    status: "active",
    deployment_mode: "saas",
    region: "local",
    workspace_count: 1,
    deployment: null,
    created_at: T0,
    suspended_at: null,
    quotas: { max_workspaces: 10, workspace_creations_per_day: 5 },
    usage: { workspaces: 1, workspaces_created_last_24h: 0 },
    ...extra,
  };
}

/** The account's one metastore in tests (region local, admin root). */
export function testMetastore(extra: Partial<MetastoreInfo> = {}): MetastoreInfo {
  return {
    metastore_id: "00000000-0000-4000-8000-0000000000e1",
    name: "dev-metastore",
    region: "local",
    owner: "root",
    storage_root: "s3://lake/metastore",
    external_access_enabled: false,
    catalog_count: 2,
    workspaces: [],
    created_at: T0,
    created_by: "system",
    updated_at: null,
    ...extra,
  };
}

export const MANAGED_PLANE: DataPlaneRegistration = {
  id: "00000000-0000-4000-8000-0000000000d1",
  name: "managed",
  kind: "managed",
  agents: [{ identity: "agent-1", revoked: false, connected: true, last_heartbeat_at: T0 }],
};

export const TEST_WORKSPACE: Workspace = { id: "00000000-0000-4000-8000-000000000001", name: "default", deployment_name: "default-abc123", created_at: 0, created_by: "system" };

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
    aiGatewayUrl: FAKE_AI_GATEWAY_URL,
    members: {},
    groupIds: {},
    groupMembers: {},
    effective: {},
    dataPlanes: { deployment_mode: "saas", agents: [] },
    instances: [],
    instanceAcls: {},
    syncedTables: [],
    changeFeeds: [],
    auditEvents: [],
    auditQueries: [],
    systemTables: { catalog: "system", tables: [] },
    accounts: [],
    platformAdmins: ["staff"],
    account: testAccount(),
    workspacesCreatedLast24h: 0,
    workspaceCreates: [],
    dataPlaneRegistrations: [structuredClone(MANAGED_PLANE)],
    products: undefined,
    metastores: [testMetastore()],
  };
}

export const db: { current: FakeDb } = { current: emptyDb() };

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

export function seedAuditEvent(extra: Partial<AuditEvent> = {}): AuditEvent {
  const event: AuditEvent = {
    event_id: crypto.randomUUID(),
    event_time: Date.now() - 60_000,
    workspace_id: TEST_WORKSPACE.id,
    principal: "ann",
    internal: false,
    job_id: null,
    source_address: "127.0.0.1",
    user_agent: "vitest",
    service: "catalog",
    action: "listCatalogs",
    method: "GET",
    path: "/api/2.1/unity-catalog/catalogs",
    status_code: 200,
    error_code: null,
    request_params: null,
    ...extra,
  };
  db.current.auditEvents.push(event);
  return event;
}
