import type { Client } from "openapi-fetch";
import { http, unwrap } from "../client";
import type { components, operations, paths } from "../schema";
import type { PermissionsChange, PermissionsList } from "../types";

// Compute of the calling workspace (business-spec compute, ADR-027): job
// pools and SQL warehouses on DuckDB (native) or Spark / Trino (add-ons an
// operator enables per account), managed by us or attached by the tenant.

type Schemas = components["schemas"];

export type EngineInfo = Schemas["EngineInfo"];
export type EngineName = EngineInfo["name"];
export type Compute = Schemas["Compute"];
export type ComputeKind = Compute["kind"];
export type ComputeState = Compute["state"];
export type RunMode = Compute["run_mode"];
export type Placement = Compute["placement"];
export type ComputeSize = Schemas["ComputeSize"];
// openapi-typescript makes fields with a default required; the server
// applies those defaults, so the request leaves them optional.
type Defaulted = "run_mode" | "placement" | "max_workers" | "auto_stop_minutes";
export type CreateCompute = Omit<Schemas["CreateCompute"], Defaulted> & Partial<Pick<Schemas["CreateCompute"], Defaulted>>;
export type ComputeConnection = Schemas["ComputeConnection"];
export type UpdateCompute = paths["/1.0/lake/computes/{id}"]["patch"]["requestBody"]["content"]["application/json"];
export type ComputeSecret = { client_id: string; client_secret: string };
export type ComputeFilter = { engine?: EngineName; kind?: ComputeKind };

export async function listEngines(): Promise<EngineInfo[]> {
  return unwrap(await http().GET("/1.0/lake/engines")).engines;
}

/** Computes the caller holds CAN_USE on (workspace admins: all). */
export async function listComputes(filter: ComputeFilter = {}): Promise<Compute[]> {
  return unwrap(await http().GET("/1.0/lake/computes", { params: { query: filter } })).computes;
}

export async function createCompute(body: CreateCompute): Promise<Compute> {
  return unwrap(await http().POST("/1.0/lake/computes", { body: body as Schemas["CreateCompute"] }));
}

export async function getCompute(id: string): Promise<Compute> {
  return unwrap(await http().GET("/1.0/lake/computes/{id}", { params: { path: { id } } }));
}

export async function updateCompute(id: string, body: UpdateCompute): Promise<Compute> {
  return unwrap(await http().PATCH("/1.0/lake/computes/{id}", { params: { path: { id } }, body }));
}

export async function deleteCompute(id: string): Promise<void> {
  unwrap(await http().DELETE("/1.0/lake/computes/{id}", { params: { path: { id } } }));
}

export async function startCompute(id: string): Promise<Compute> {
  return unwrap(await http().POST("/1.0/lake/computes/{id}/start", { params: { path: { id } } }));
}

export async function stopCompute(id: string): Promise<Compute> {
  return unwrap(await http().POST("/1.0/lake/computes/{id}/stop", { params: { path: { id } } }));
}

/** Attached computes only (CAN_MANAGE); never carries the secret. */
export async function getComputeConnection(id: string): Promise<ComputeConnection> {
  return unwrap(await http().GET("/1.0/lake/computes/{id}/connection", { params: { path: { id } } }));
}

/** IS_OWNER: a new secret for the compute principal, shown once; the old one stops working. */
export async function rotateComputeSecret(id: string): Promise<ComputeSecret> {
  return unwrap(await http().POST("/1.0/lake/computes/{id}/secret", { params: { path: { id } } }));
}

// The compute ACL (business-spec workspace_objects compute: CAN_USE,
// CAN_MONITOR, CAN_MANAGE, IS_OWNER). The contract has no operation for it
// yet; these follow getJobPermissions / updateJobPermissions and
// getDatabaseInstancePermissions on /computes/{id}/permissions, typed with the
// job operations' shapes until the contract names them.
type ComputeAclPaths = {
  "/1.0/lake/computes/{id}/permissions": {
    parameters: { query?: never; header?: never; path?: never; cookie?: never };
    get: operations["getJobPermissions"];
    put?: never;
    post?: never;
    delete?: never;
    options?: never;
    head?: never;
    patch: operations["updateJobPermissions"];
    trace?: never;
  };
};

function aclClient(): Client<ComputeAclPaths> {
  return http() as unknown as Client<ComputeAclPaths>;
}

export async function getComputePermissions(id: string): Promise<PermissionsList> {
  return unwrap(await aclClient().GET("/1.0/lake/computes/{id}/permissions", { params: { path: { id } } }));
}

export async function updateComputePermissions(id: string, changes: PermissionsChange[]): Promise<PermissionsList> {
  return unwrap(await aclClient().PATCH("/1.0/lake/computes/{id}/permissions", { params: { path: { id } }, body: { changes } }));
}

export type ComputeHealth = Schemas["ComputeHealth"];

/** CAN_MONITOR: state timeline, jobs, worker samples and agent heartbeats (business-spec insights.compute_health). */
export async function getComputeHealth(id: string, windowMinutes = 60): Promise<ComputeHealth> {
  return unwrap(
    await http().GET("/1.0/lake/computes/{id}/health", { params: { path: { id }, query: { window_minutes: windowMinutes } } }),
  );
}
