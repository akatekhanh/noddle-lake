// Short names for the generated OpenAPI shapes (schema.d.ts is generated from
// contracts/openapi.yaml by `npm run generate`; never hand-write API types).
import type { components } from "./schema";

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

/** Securable types served by getPermissions/updatePermissions in this phase. */
export type SecurableType = "metastore" | "catalog" | "schema" | "table";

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
