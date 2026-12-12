import { http, unwrap } from "../client";
import type { components, paths } from "../schema";
import type { RegisteredModel } from "../types";
import { listRegisteredModels } from "./uc-objects";

// The AI platform's control-plane operations (business-spec ai, openapi
// "Phase 10", x-product ai): serving endpoints and their usage, vector search
// endpoints and indexes, feature tables. Calls that carry prompts, answers or
// index rows go to the AI gateway in the data plane instead
// (src/lib/gateway/ai-gateway.ts).

type Schemas = components["schemas"];

export type ServingEndpoint = Schemas["ServingEndpoint"];
export type ServingEndpointConfig = Schemas["ServingEndpointConfig"];
export type ServedEntity = Schemas["ServedEntity"];
export type CreateServingEndpoint = Schemas["CreateServingEndpoint"];
export type ServingState = ServingEndpoint["state"];
export type ServingLevel = NonNullable<ServingEndpoint["caller_level"]>;
export type TrafficRoute = NonNullable<ServingEndpointConfig["traffic"]>[number];
export type RateLimit = NonNullable<ServingEndpointConfig["rate_limits"]>[number];
export type Guardrails = NonNullable<ServingEndpointConfig["guardrails"]>;
export type PiiMode = NonNullable<Guardrails["pii"]>;
export type ExternalModel = NonNullable<ServedEntity["external_model"]>;
export type ModelTask = NonNullable<ExternalModel["task"]>;
export type ServingSize = NonNullable<ServedEntity["compute_size"]>;
export type UsageBucket = NonNullable<
  paths["/1.0/lake/serving-endpoints/{name}/usage"]["get"]["responses"]["200"]["content"]["application/json"]["buckets"]
>[number];

export type VectorSearchEndpoint = Schemas["VectorSearchEndpoint"];
export type VectorIndex = Schemas["VectorIndex"];
export type CreateVectorIndex = Schemas["CreateVectorIndex"];
export type FeatureTable = Schemas["FeatureTable"];
export type CreateFeatureTable = paths["/1.0/lake/feature-tables"]["post"]["requestBody"]["content"]["application/json"];

// Serving endpoints -----------------------------------------------------------

/** Endpoints the caller holds at least CAN_VIEW on. */
export async function listServingEndpoints(): Promise<ServingEndpoint[]> {
  return unwrap(await http().GET("/1.0/lake/serving-endpoints")).endpoints ?? [];
}

export async function getServingEndpoint(name: string): Promise<ServingEndpoint> {
  return unwrap(await http().GET("/1.0/lake/serving-endpoints/{name}", { params: { path: { name } } }));
}

/** EXECUTE on each served model and USE CONNECTION on each connection are checked as the caller, who becomes the creator. */
export async function createServingEndpoint(body: CreateServingEndpoint): Promise<ServingEndpoint> {
  return unwrap(await http().POST("/1.0/lake/serving-endpoints", { body }));
}

/** Replaces served entities, traffic and gateway settings (CAN_MANAGE). */
export async function updateServingEndpointConfig(name: string, body: ServingEndpointConfig): Promise<ServingEndpoint> {
  return unwrap(await http().PUT("/1.0/lake/serving-endpoints/{name}", { params: { path: { name } }, body }));
}

export async function deleteServingEndpoint(name: string): Promise<void> {
  unwrap(await http().DELETE("/1.0/lake/serving-endpoints/{name}", { params: { path: { name } } }));
}

/** Usage buckets (M1 counts only) between two epoch-ms instants. */
export async function getServingEndpointUsage(name: string, startTime: number, endTime: number): Promise<UsageBucket[]> {
  const data = unwrap(
    await http().GET("/1.0/lake/serving-endpoints/{name}/usage", {
      params: { path: { name }, query: { start_time: startTime, end_time: endTime } },
    }),
  );
  return data.buckets ?? [];
}

// Vector search ---------------------------------------------------------------

export async function listVectorSearchEndpoints(): Promise<VectorSearchEndpoint[]> {
  return unwrap(await http().GET("/1.0/lake/vector-search/endpoints")).endpoints ?? [];
}

export async function createVectorSearchEndpoint(name: string): Promise<VectorSearchEndpoint> {
  return unwrap(await http().POST("/1.0/lake/vector-search/endpoints", { body: { name } }));
}

/** Deletes the endpoint with its indexes (CAN_MANAGE). */
export async function deleteVectorSearchEndpoint(name: string): Promise<void> {
  unwrap(await http().DELETE("/1.0/lake/vector-search/endpoints/{name}", { params: { path: { name } } }));
}

/** Indexes the caller can SELECT, optionally on one endpoint. */
export async function listVectorIndexes(endpointName?: string): Promise<VectorIndex[]> {
  const data = unwrap(await http().GET("/1.0/lake/vector-search/indexes", { params: { query: { endpoint_name: endpointName } } }));
  return data.indexes ?? [];
}

/** CAN_USE on the endpoint, CREATE TABLE on the schema and SELECT on the source; the first sync is queued. */
export async function createVectorIndex(body: CreateVectorIndex): Promise<VectorIndex> {
  return unwrap(await http().POST("/1.0/lake/vector-search/indexes", { body }));
}

export async function getVectorIndex(name: string): Promise<VectorIndex> {
  return unwrap(await http().GET("/1.0/lake/vector-search/indexes/{name}", { params: { path: { name } } }));
}

export async function deleteVectorIndex(name: string): Promise<void> {
  unwrap(await http().DELETE("/1.0/lake/vector-search/indexes/{name}", { params: { path: { name } } }));
}

/** Queues a sync job from the source table's latest snapshot (MANAGE on the index). */
export async function syncVectorIndex(name: string): Promise<VectorIndex> {
  return unwrap(await http().POST("/1.0/lake/vector-search/indexes/{name}/sync", { params: { path: { name } } }));
}

// Feature tables --------------------------------------------------------------

export async function listFeatureTables(): Promise<FeatureTable[]> {
  return unwrap(await http().GET("/1.0/lake/feature-tables")).tables ?? [];
}

export async function createFeatureTable(body: CreateFeatureTable): Promise<FeatureTable> {
  return unwrap(await http().POST("/1.0/lake/feature-tables", { body }));
}

// Registered models across the catalog -------------------------------------------

/** Registered models across every catalog the caller can see, in one call (listRegisteredModels without catalog/schema). */
export function listAllRegisteredModels(): Promise<RegisteredModel[]> {
  return listRegisteredModels();
}
