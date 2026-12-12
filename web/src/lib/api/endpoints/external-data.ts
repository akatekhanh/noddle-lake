import { namedTokenKey } from "@/lib/gateway/data-token";
import { gatewayRequest } from "@/lib/gateway/request";
import { fetchAllPages, http, unwrap } from "../client";
import type {
  Connection,
  CreateConnection,
  CreateExternalLocation,
  CreateServiceCredential,
  CreateStorageCredential,
  ExternalLocation,
  ServiceCredential,
  StorageCredential,
  UpdateConnection,
} from "../types";

// Metastore-level external data (phase 9): storage credentials, external
// locations, connections and service credentials. Secret fields (keys,
// passwords, api keys) are write-only and never returned. A connection's
// secret options never reach the metastore (it refuses them): they go to the
// query gateway of one workspace's data plane with a data token
// (putConnectionSecrets, x-served-by query_gateway).

export function listStorageCredentials(): Promise<StorageCredential[]> {
  return fetchAllPages(async (page_token) => {
    const data = unwrap(await http().GET("/2.1/unity-catalog/storage-credentials", { params: { query: { page_token } } }));
    return { items: data.storage_credentials ?? [], next: data.next_page_token ?? undefined };
  });
}

export async function getStorageCredential(name: string): Promise<StorageCredential> {
  return unwrap(await http().GET("/2.1/unity-catalog/storage-credentials/{name}", { params: { path: { name } } }));
}

export async function createStorageCredential(body: CreateStorageCredential): Promise<StorageCredential> {
  return unwrap(await http().POST("/2.1/unity-catalog/storage-credentials", { body }));
}

export async function deleteStorageCredential(name: string): Promise<void> {
  unwrap(await http().DELETE("/2.1/unity-catalog/storage-credentials/{name}", { params: { path: { name } } }));
}

export function listExternalLocations(): Promise<ExternalLocation[]> {
  return fetchAllPages(async (page_token) => {
    const data = unwrap(await http().GET("/2.1/unity-catalog/external-locations", { params: { query: { page_token } } }));
    return { items: data.external_locations ?? [], next: data.next_page_token ?? undefined };
  });
}

export async function getExternalLocation(name: string): Promise<ExternalLocation> {
  return unwrap(await http().GET("/2.1/unity-catalog/external-locations/{name}", { params: { path: { name } } }));
}

export async function createExternalLocation(body: CreateExternalLocation): Promise<ExternalLocation> {
  return unwrap(await http().POST("/2.1/unity-catalog/external-locations", { body }));
}

export async function deleteExternalLocation(name: string): Promise<void> {
  unwrap(await http().DELETE("/2.1/unity-catalog/external-locations/{name}", { params: { path: { name } } }));
}

export function listConnections(): Promise<Connection[]> {
  return fetchAllPages(async (page_token) => {
    const data = unwrap(await http().GET("/2.1/unity-catalog/connections", { params: { query: { page_token } } }));
    return { items: data.connections ?? [], next: data.next_page_token ?? undefined };
  });
}

export async function getConnection(name: string): Promise<Connection> {
  return unwrap(await http().GET("/2.1/unity-catalog/connections/{name}", { params: { path: { name } } }));
}

export async function createConnection(body: CreateConnection): Promise<Connection> {
  return unwrap(await http().POST("/2.1/unity-catalog/connections", { body }));
}

/** Non-secret options, comment, owner or a new name (MANAGE or owner). */
export async function updateConnection(name: string, body: UpdateConnection): Promise<Connection> {
  return unwrap(await http().PATCH("/2.1/unity-catalog/connections/{name}", { params: { path: { name } }, body }));
}

/**
 * Replaces the connection's secret options (MANAGE) in the data plane of
 * `workspaceName`: the browser calls that data plane's query gateway with a
 * data token minted in the workspace, so the values never pass the control plane.
 */
export async function putConnectionSecrets(workspaceName: string, name: string, options: Record<string, string>): Promise<void> {
  await gatewayRequest<void>(namedTokenKey(workspaceName), `/1.0/lake/connections/${encodeURIComponent(name)}/secret-options`, {
    method: "PUT",
    body: { options },
    inWorkspace: workspaceName,
  });
}

export async function deleteConnection(name: string): Promise<void> {
  unwrap(await http().DELETE("/2.1/unity-catalog/connections/{name}", { params: { path: { name } } }));
}

export function listServiceCredentials(): Promise<ServiceCredential[]> {
  return fetchAllPages(async (page_token) => {
    const data = unwrap(await http().GET("/2.1/unity-catalog/credentials", { params: { query: { page_token } } }));
    return { items: data.credentials ?? [], next: data.next_page_token ?? undefined };
  });
}

export async function getServiceCredential(name: string): Promise<ServiceCredential> {
  return unwrap(await http().GET("/2.1/unity-catalog/credentials/{name}", { params: { path: { name } } }));
}

export async function createServiceCredential(body: CreateServiceCredential): Promise<ServiceCredential> {
  return unwrap(await http().POST("/2.1/unity-catalog/credentials", { body }));
}

export async function deleteServiceCredential(name: string): Promise<void> {
  unwrap(await http().DELETE("/2.1/unity-catalog/credentials/{name}", { params: { path: { name } } }));
}
