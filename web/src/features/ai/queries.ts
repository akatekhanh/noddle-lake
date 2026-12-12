import { useMutation, useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import {
  createFeatureTable,
  createServingEndpoint,
  createVectorIndex,
  createVectorSearchEndpoint,
  deleteServingEndpoint,
  deleteVectorIndex,
  deleteVectorSearchEndpoint,
  getServingEndpoint,
  getServingEndpointUsage,
  getVectorIndex,
  listAllRegisteredModels,
  listFeatureTables,
  listServingEndpoints,
  listVectorIndexes,
  listVectorSearchEndpoints,
  syncVectorIndex,
  updateServingEndpointConfig,
  type CreateFeatureTable,
  type CreateServingEndpoint,
  type CreateVectorIndex,
  type ServingEndpoint,
  type ServingEndpointConfig,
  type VectorIndex,
  type VectorSearchEndpoint,
} from "@/lib/api/endpoints/ai";
import { listConnections } from "@/lib/api/endpoints/external-data";
import { aiGatewayBaseUrl, resolveAiGatewayUrl } from "@/lib/gateway/ai-gateway";
import { pollWhile } from "@/lib/api/polling";
import { refreshAfterWrite } from "@/lib/api/query-client";

// Query keys and hooks of the AI areas, per workspace. Endpoints and indexes
// poll while they are provisioning or syncing.
export const aiKeys = {
  all: (ws: string) => ["ai", ws] as const,
  models: (ws: string) => ["ai", ws, "models"] as const,
  connections: (ws: string) => ["ai", ws, "connections"] as const,
  endpoints: (ws: string) => ["ai", ws, "serving"] as const,
  endpoint: (ws: string, name: string) => ["ai", ws, "serving", name] as const,
  usage: (ws: string, name: string, window: number) => ["ai", ws, "serving", name, "usage", window] as const,
  vectorEndpoints: (ws: string) => ["ai", ws, "vector-endpoints"] as const,
  index: (ws: string, name: string) => ["ai", ws, "vector-index", name] as const,
  /** listVectorIndexes per endpoint (a separate prefix from single indexes). */
  indexLists: (ws: string) => ["ai", ws, "vector-index-lists"] as const,
  indexList: (ws: string, endpoint: string) => ["ai", ws, "vector-index-lists", endpoint] as const,
  featureTables: (ws: string) => ["ai", ws, "feature-tables"] as const,
  gatewayUrl: (ws: string) => ["ai", ws, "gateway-url"] as const,
};

function useWs(): string {
  return useWorkspaceRoute().workspace.id;
}

/**
 * The AI gateway's base URL for this workspace (DataToken.ai_gateway_url,
 * falling back to configuration). Only the URL is cached, never the token.
 */
export function useAiGatewayUrl(): string {
  const name = useWorkspaceRoute().workspace.name;
  const url = useQuery({ queryKey: aiKeys.gatewayUrl(name), queryFn: () => resolveAiGatewayUrl(name), staleTime: 5 * 60_000, retry: false });
  return url.data ?? aiGatewayBaseUrl();
}

// Models and connections -------------------------------------------------------

/** Registered models across every catalog and schema the caller can list. */
export function useAllModels() {
  const ws = useWs();
  return useQuery({ queryKey: aiKeys.models(ws), queryFn: listAllRegisteredModels, staleTime: 30_000 });
}

/** OPENAI_COMPATIBLE connections (provider keys, BYOK); USE CONNECTION is checked on create. */
export function useProviderConnections() {
  const ws = useWs();
  return useQuery({
    queryKey: aiKeys.connections(ws),
    queryFn: listConnections,
    staleTime: 60_000,
    select: (connections) => connections.filter((c) => c.connection_type === "OPENAI_COMPATIBLE"),
  });
}

// Serving endpoints -------------------------------------------------------------

const servingBusy = (e: ServingEndpoint) => e.state === "NOT_READY";

export function useServingEndpoints() {
  const ws = useWs();
  return useQuery({
    queryKey: aiKeys.endpoints(ws),
    queryFn: listServingEndpoints,
    ...pollWhile<ServingEndpoint[]>((data) => Boolean(data?.some(servingBusy))),
  });
}

export function useServingEndpoint(name: string) {
  const ws = useWs();
  return useQuery({
    queryKey: aiKeys.endpoint(ws, name),
    queryFn: () => getServingEndpoint(name),
    ...pollWhile<ServingEndpoint>((data) => Boolean(data && servingBusy(data))),
  });
}

/** Usage over the last `windowMs`, bucketed by the server. */
export function useServingUsage(name: string, windowMs: number, now: number) {
  const ws = useWs();
  return useQuery({
    queryKey: aiKeys.usage(ws, name, windowMs),
    queryFn: () => getServingEndpointUsage(name, now - windowMs, now),
    refetchInterval: 60_000,
    refetchIntervalInBackground: false,
  });
}

/** Last-24-hours usage of several endpoints at once (the AI gateway overview). */
export function useUsageSummaries(names: string[], now: number) {
  const ws = useWs();
  const day = 24 * 3_600_000;
  return useQueries({
    queries: names.map((name) => ({
      queryKey: aiKeys.usage(ws, name, day),
      queryFn: () => getServingEndpointUsage(name, now - day, now),
      staleTime: 60_000,
    })),
  });
}

function useServingWrite<V>(write: (vars: V) => Promise<ServingEndpoint>) {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({
    mutationFn: write,
    onSuccess: (endpoint) => {
      client.setQueryData(aiKeys.endpoint(ws, endpoint.name), endpoint);
      void refreshAfterWrite(client, aiKeys.endpoints(ws));
    },
  });
}

export function useCreateServingEndpoint() {
  return useServingWrite((body: CreateServingEndpoint) => createServingEndpoint(body));
}

export function useUpdateServingConfig(name: string) {
  return useServingWrite((config: ServingEndpointConfig) => updateServingEndpointConfig(name, config));
}

export function useDeleteServingEndpoint() {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({
    mutationFn: deleteServingEndpoint,
    onSuccess: (_result, name) => {
      client.removeQueries({ queryKey: aiKeys.endpoint(ws, name) });
      void refreshAfterWrite(client, aiKeys.endpoints(ws));
    },
  });
}

// Vector search -------------------------------------------------------------------

export function useVectorEndpoints() {
  const ws = useWs();
  return useQuery({
    queryKey: aiKeys.vectorEndpoints(ws),
    queryFn: listVectorSearchEndpoints,
    ...pollWhile<VectorSearchEndpoint[]>((data) => Boolean(data?.some((e) => e.state === "PROVISIONING"))),
  });
}

export function useCreateVectorEndpoint() {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({ mutationFn: createVectorSearchEndpoint, onSuccess: () => refreshAfterWrite(client, aiKeys.vectorEndpoints(ws)) });
}

export function useDeleteVectorEndpoint() {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({ mutationFn: deleteVectorSearchEndpoint, onSuccess: () => refreshAfterWrite(client, aiKeys.vectorEndpoints(ws)) });
}

const indexBusy = (i: VectorIndex) => i.status === "PROVISIONING" || i.status === "SYNCING";

/** Indexes on one endpoint the caller can SELECT; polls while one provisions or syncs. */
export function useEndpointIndexes(endpoint: string) {
  const ws = useWs();
  return useQuery({
    queryKey: aiKeys.indexList(ws, endpoint),
    queryFn: () => listVectorIndexes(endpoint),
    ...pollWhile<VectorIndex[]>((data) => Boolean(data?.some(indexBusy))),
  });
}

export function useVectorIndex(name: string, enabled = true) {
  const ws = useWs();
  return useQuery({
    queryKey: aiKeys.index(ws, name),
    queryFn: () => getVectorIndex(name),
    enabled: enabled && name !== "",
    ...pollWhile<VectorIndex>((data) => Boolean(data && indexBusy(data))),
  });
}

function useIndexWrite<V>(write: (vars: V) => Promise<VectorIndex>) {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({
    mutationFn: write,
    onSuccess: (index) => {
      client.setQueryData(aiKeys.index(ws, index.name), index);
      void refreshAfterWrite(client, aiKeys.vectorEndpoints(ws));
      void refreshAfterWrite(client, aiKeys.indexLists(ws));
    },
  });
}

export function useCreateVectorIndex() {
  return useIndexWrite((body: CreateVectorIndex) => createVectorIndex(body));
}

export function useSyncVectorIndex() {
  return useIndexWrite(syncVectorIndex);
}

export function useDeleteVectorIndex() {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({
    mutationFn: deleteVectorIndex,
    onSuccess: (_result, name) => {
      client.removeQueries({ queryKey: aiKeys.index(ws, name) });
      void refreshAfterWrite(client, aiKeys.vectorEndpoints(ws));
      void refreshAfterWrite(client, aiKeys.indexLists(ws));
    },
  });
}

// Feature tables -------------------------------------------------------------------

export function useFeatureTables() {
  const ws = useWs();
  return useQuery({ queryKey: aiKeys.featureTables(ws), queryFn: listFeatureTables });
}

export function useCreateFeatureTable() {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: CreateFeatureTable) => createFeatureTable(body),
    onSuccess: () => refreshAfterWrite(client, aiKeys.featureTables(ws)),
  });
}
