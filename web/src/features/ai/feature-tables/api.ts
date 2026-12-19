import { http, unwrap } from "@/lib/api/client";
import type { components } from "@/lib/api/schema";

// Online feature serving (business-spec ai.feature_serving, phase 17 P17c):
// online tables (feature tables published to a database instance as
// read-only synced tables) and feature specs (function securables with
// lookups and on-demand functions). Refreshing and unpublishing an online
// table are its synced table's operations (lib/api/endpoints/oltp).

type Schemas = components["schemas"];

export type OnlineTable = Schemas["OnlineTable"];
export type OnlineState = OnlineTable["state"];
export type CreateOnlineTable = Schemas["CreateOnlineTable"];
export type FeatureSpec = Schemas["FeatureSpec"];
export type CreateFeatureSpec = Schemas["CreateFeatureSpec"];
export type FeatureLookup = Schemas["FeatureLookup"];
export type OnDemandFeature = Schemas["OnDemandFeature"];

/** Online tables of the workspace whose feature table the caller can SELECT. */
export async function listOnlineTables(): Promise<OnlineTable[]> {
  return unwrap(await http().GET("/1.0/lake/online-tables")).online_tables;
}

/** MANAGE on the feature table and CAN_MANAGE on the instance; the first copy is queued. */
export async function createOnlineTable(body: CreateOnlineTable): Promise<OnlineTable> {
  return unwrap(await http().POST("/1.0/lake/online-tables", { body }));
}

/** Feature specs the caller may browse. */
export async function listFeatureSpecs(): Promise<FeatureSpec[]> {
  return unwrap(await http().GET("/1.0/lake/feature-specs")).feature_specs;
}

/** CREATE FUNCTION on the schema, SELECT on each lookup table, EXECUTE on each function. */
export async function createFeatureSpec(body: CreateFeatureSpec): Promise<FeatureSpec> {
  return unwrap(await http().POST("/1.0/lake/feature-specs", { body }));
}

export async function getFeatureSpec(name: string): Promise<FeatureSpec> {
  return unwrap(await http().GET("/1.0/lake/feature-specs/{name}", { params: { path: { name } } }));
}
