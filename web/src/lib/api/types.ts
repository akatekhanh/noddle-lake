// Short names for the generated OpenAPI shapes (schema.d.ts is generated from
// contracts/openapi.yaml by `npm run generate`; never hand-write API types).
import type { components, paths } from "./schema";

type Schemas = components["schemas"];

export type CatalogInfo = Schemas["CatalogInfo"];
export type CreateCatalog = Schemas["CreateCatalog"];
export type UpdateCatalog = Schemas["UpdateCatalog"];
export type SchemaInfo = Schemas["SchemaInfo"];
export type CreateSchema = Schemas["CreateSchema"];
export type TableInfo = Schemas["TableInfo"];
export type ColumnInfo = Schemas["ColumnInfo"];
export type PermissionsList = Schemas["PermissionsList"];
export type PrivilegeAssignment = PermissionsList["privilege_assignments"][number];
export type PermissionsChange = Schemas["PermissionsChange"];
export type WorkspaceBinding = Schemas["WorkspaceBinding"];
export type WorkspaceBindings = Schemas["WorkspaceBindings"];
export type UpdateWorkspaceBindings = Schemas["UpdateWorkspaceBindings"];
export type Workspace = Schemas["Workspace"];
export type WorkspaceMembers = Schemas["WorkspaceMembers"];
export type TablePolicies = Schemas["TablePolicies"];
export type PolicyDefinition = Schemas["PolicyDefinition"];
export type ColumnMask = TablePolicies["column_masks"][number];
export type ScimGroup = Schemas["ScimGroup"];
export type ErrorCode = Schemas["ErrorResponse"]["error_code"];
/** A securable a refusal was about (ErrorResponse.details, Statement.error.details). */
export type RefusedSecurable = Schemas["RefusedSecurable"];

/**
 * Securable types of business-spec securables that the console grants on
 * (getPermissions/updatePermissions). endpoints/permissions.ts maps them to
 * the API's path type (storage and service credentials are `credential`).
 */
export type SecurableType =
  | "metastore"
  | "catalog"
  | "schema"
  | "table"
  | "volume"
  | "function"
  | "registered_model"
  | "storage_credential"
  | "external_location"
  | "connection"
  | "service_credential";

// Jobs and serving.
export type Job = Schemas["Job"];
export type JobKind = Job["kind"];
export type JobStatus = Job["status"];
export type Mart = Schemas["Mart"];
export type CreateMart = Schemas["CreateMart"];
export type DataToken = Schemas["DataToken"];

// Console support: the caller, account workspaces, data planes.
export type CurrentPrincipal = Schemas["CurrentPrincipal"];
export type WorkspaceRole = CurrentPrincipal["workspaces"][number];
export type WorkspaceLevel = WorkspaceRole["level"];
export type AccountWorkspace = Schemas["AccountWorkspace"];
export type DataPlanes = Schemas["DataPlanes"];
export type ConnectedAgent = DataPlanes["agents"][number];
export type WorkspaceMember = WorkspaceMembers["members"][number];

// Effective privileges with their sources (getEffectivePermissions).
export type EffectivePermissions = Schemas["EffectivePermissions"];
export type EffectivePrivilege = EffectivePermissions["privileges"][number];
export type PrivilegeSource = EffectivePrivilege["sources"][number];
export type PrivilegeSourceKind = PrivilegeSource["kind"];

// SCIM groups.
export type ScimMember = Schemas["ScimMember"];
export type ScimPatchOp = Schemas["ScimPatchOp"];

// Operational Postgres (oltp).
export type DatabaseInstance = Schemas["DatabaseInstance"];
export type CreateDatabaseInstance = Schemas["CreateDatabaseInstance"];
export type SyncedTable = Schemas["SyncedTable"];
export type CreateSyncedTable = Schemas["CreateSyncedTable"];
export type SyncedTableMode = NonNullable<CreateSyncedTable["mode"]>;
export type ChangeFeed = Schemas["ChangeFeed"];
export type CreateChangeFeed = Schemas["CreateChangeFeed"];

// Audit log and system tables.
export type AuditEvent = Schemas["AuditEvent"];
export type AuditEventList = Schemas["AuditEventList"];
export type AuditOutcome = NonNullable<NonNullable<paths["/1.0/lake/audit-events"]["get"]["parameters"]["query"]>["outcome"]>;
export type SystemTables = Schemas["SystemTables"];
export type SystemTable = SystemTables["tables"][number];
export type SystemColumn = SystemTable["columns"][number];

// Tenancy (phase 5, business-spec tenancy): accounts as the platform sees
// them, the calling account's summary, and registered data planes.
export type Account = Schemas["Account"];
export type CreatedAccount = Schemas["CreatedAccount"];
export type CreateAccount = Schemas["CreateAccount"];
export type AccountQuotas = Schemas["AccountQuotas"];
export type AccountStatus = Account["status"];
export type DeploymentMode = Account["deployment_mode"];
export type AccountDeployment = NonNullable<Account["deployment"]>;
/** Add-on compute engines a platform admin enables per account (ADR-027); DuckDB is always on. */
export type AddOnEngine = NonNullable<Account["engines"]>[number];
export type UpdateAccount = NonNullable<paths["/1.0/platform/accounts/{id}"]["patch"]["requestBody"]>["content"]["application/json"];
/** A data plane with its registered agents (listDataPlaneRegistrations). */
export type DataPlaneRegistration = Schemas["DataPlane"];
export type DataPlaneKind = DataPlaneRegistration["kind"];
export type RegisteredAgent = DataPlaneRegistration["agents"][number];

// Products (business-spec products): what an account bought, per workspace.
export type ProductId = NonNullable<CurrentPrincipal["products"]>[number];

// Metastores (account console Catalog area; getMetastoreSummary for the explorer).
export type MetastoreInfo = Schemas["MetastoreInfo"];
export type MetastoreSummary = paths["/2.1/unity-catalog/metastore_summary"]["get"]["responses"]["200"]["content"]["application/json"];
export type UpdateMetastore = NonNullable<paths["/2.1/unity-catalog/metastores/{id}"]["patch"]["requestBody"]>["content"]["application/json"];

// Phase 9 - Unity Catalog objects in a schema (volumes, functions, models).
export type Volume = Schemas["Volume"];
export type CreateVolume = Schemas["CreateVolume"];
export type VolumeType = CreateVolume["volume_type"];
export type UcFunction = Schemas["Function"];
export type CreateFunction = Schemas["CreateFunction"];
export type FunctionParam = NonNullable<CreateFunction["input_params"]>[number];
export type RegisteredModel = Schemas["RegisteredModel"];
export type CreateRegisteredModel = Schemas["CreateRegisteredModel"];
export type ModelAlias = NonNullable<RegisteredModel["aliases"]>[number];
export type ModelVersion = Schemas["ModelVersion"];
export type ModelVersionStatus = ModelVersion["status"];

// Phase 9 - metastore-level external data (account console Catalog).
export type StorageCredential = Schemas["StorageCredential"];
export type CreateStorageCredential = Schemas["CreateStorageCredential"];
export type StorageCredentialKind = CreateStorageCredential["kind"];
export type ExternalLocation = Schemas["ExternalLocation"];
export type CreateExternalLocation = Schemas["CreateExternalLocation"];
export type Connection = Schemas["Connection"];
export type CreateConnection = Schemas["CreateConnection"];
export type ConnectionType = CreateConnection["connection_type"];
export type UpdateConnection = Schemas["UpdateConnection"];
export type ServiceCredential = Schemas["ServiceCredential"];
export type CreateServiceCredential = Schemas["CreateServiceCredential"];

// Phase 9 - identities, roles, entitlements (business-spec identity_objects, entitlements).
export type ScimUser = Schemas["ScimUser"];
export type ScimServicePrincipal = Schemas["ScimServicePrincipal"];
/** Account-level role on a user, service principal or group (only account_admin exists). */
export type AccountRole = NonNullable<NonNullable<ScimUser["roles"]>[number]["value"]>;
export type ServicePrincipalSecret = Schemas["ServicePrincipalSecret"];
export type RuleSet = Schemas["RuleSet"];
export type GrantRule = RuleSet["grant_rules"][number];
export type IdentityRole = GrantRule["role"];
export type WorkspaceAssignment = Schemas["WorkspaceAssignment"];
export type AssignmentEntitlement = NonNullable<
  paths["/1.0/lake/workspaces/{id}/assignments/{principal}"]["put"]["requestBody"]
>["content"]["application/json"]["entitlements"][number];

// Phase 9 - the generic permissions API over workspace objects (business-spec permissions_api).
export type ObjectPermissions = Schemas["ObjectPermissions"];
export type ObjectAclEntry = ObjectPermissions["access_control_list"][number];
export type ObjectPermission = ObjectAclEntry["all_permissions"][number];
export type ObjectAclUpdate = Schemas["ObjectAclUpdate"];
export type PermissionObjectType = paths["/1.0/lake/permissions/{object_type}/{object_id}"]["get"]["parameters"]["path"]["object_type"];
export type PermissionLevelInfo = NonNullable<
  paths["/1.0/lake/permissions/{object_type}/{object_id}/permission-levels"]["get"]["responses"]["200"]["content"]["application/json"]["permission_levels"]
>[number];

// Phase 9 - workspace objects: compute policies, secret scopes, tokens.
export type ComputePolicy = Schemas["ComputePolicy"];
export type ComputeSize = Schemas["ComputeSize"];
export type SecretScope = Schemas["SecretScope"];
export type SecretKey = NonNullable<
  paths["/1.0/lake/secret-scopes/{id}/secrets"]["get"]["responses"]["200"]["content"]["application/json"]["secrets"]
>[number];
export type PersonalAccessToken = Schemas["PersonalAccessToken"];

// Platform operations (phase 11, business-spec platform_operations): usage,
// staff, support access, closures, notices and the fleet.
export type Meter = Schemas["Meter"];
export type UsageSummary = Schemas["UsageSummary"];
export type UsageRow = UsageSummary["rows"][number];
export type StaffMember = Schemas["StaffMember"];
export type StaffRole = StaffMember["roles"][number];
export type StaffAction = Schemas["StaffAction"];
export type SupportAccess = Schemas["SupportAccess"];
export type SupportState = SupportAccess["state"];
export type SupportAccountView = Schemas["SupportAccountView"];
export type AccountClosure = Schemas["AccountClosure"];
export type ClosureState = AccountClosure["state"];
export type Notice = Schemas["Notice"];
export type NoticeKind = Notice["kind"];
export type Release = Schemas["Release"];
export type MaintenanceWindow = Schemas["MaintenanceWindow"];
export type FleetSettings = Schemas["FleetSettings"];
export type FeatureFlag = Schemas["FeatureFlag"];
export type Fleet = Schemas["Fleet"];
export type FleetPlane = Fleet["data_planes"][number];
export type FleetAgent = FleetPlane["agents"][number];
export type FleetAccount = Fleet["accounts"][number];
