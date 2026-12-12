import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  createConnection,
  createExternalLocation,
  createServiceCredential,
  createStorageCredential,
  deleteConnection,
  deleteExternalLocation,
  deleteServiceCredential,
  deleteStorageCredential,
  getConnection,
  getExternalLocation,
  getServiceCredential,
  getStorageCredential,
  listConnections,
  listExternalLocations,
  listServiceCredentials,
  listStorageCredentials,
  putConnectionSecrets,
  updateConnection,
} from "@/lib/api/endpoints/external-data";
import { useWorkspaces } from "@/lib/api/queries";
import { refreshAfterWrite } from "@/lib/api/query-client";
import type { CreateConnection, CreateExternalLocation, CreateServiceCredential, CreateStorageCredential, UpdateConnection } from "@/lib/api/types";

/** Metastore-level external data securables (business-spec securables). */
export type ExternalKind = "storage_credential" | "external_location" | "connection" | "service_credential";

export const externalKeys = {
  list: (kind: ExternalKind) => ["external-data", kind] as const,
  detail: (kind: ExternalKind, name: string) => ["external-data", kind, name] as const,
};

export function useStorageCredentials() {
  return useQuery({ queryKey: externalKeys.list("storage_credential"), queryFn: listStorageCredentials });
}

export function useExternalLocations() {
  return useQuery({ queryKey: externalKeys.list("external_location"), queryFn: listExternalLocations });
}

export function useConnections() {
  return useQuery({ queryKey: externalKeys.list("connection"), queryFn: listConnections });
}

export function useServiceCredentials() {
  return useQuery({ queryKey: externalKeys.list("service_credential"), queryFn: listServiceCredentials });
}

const getters = {
  storage_credential: getStorageCredential,
  external_location: getExternalLocation,
  connection: getConnection,
  service_credential: getServiceCredential,
} as const;

/** One securable of any kind (the detail slide-over). */
export function useExternalObject(kind: ExternalKind, name: string | null) {
  return useQuery({
    queryKey: externalKeys.detail(kind, name ?? ""),
    queryFn: () => getters[kind](name!) as Promise<Record<string, unknown> & { name?: string; owner?: string; comment?: string | null }>,
    enabled: name !== null,
  });
}

function useCreate<B, R>(kind: ExternalKind, create: (body: B) => Promise<R>) {
  const client = useQueryClient();
  return useMutation({ mutationFn: create, onSuccess: () => refreshAfterWrite(client, externalKeys.list(kind)) });
}

export const useCreateStorageCredential = () => useCreate("storage_credential", (body: CreateStorageCredential) => createStorageCredential(body));
export const useCreateExternalLocation = () => useCreate("external_location", (body: CreateExternalLocation) => createExternalLocation(body));
export const useCreateConnection = () => useCreate("connection", (body: CreateConnection) => createConnection(body));
export const useCreateServiceCredential = () => useCreate("service_credential", (body: CreateServiceCredential) => createServiceCredential(body));

const deleters = {
  storage_credential: deleteStorageCredential,
  external_location: deleteExternalLocation,
  connection: deleteConnection,
  service_credential: deleteServiceCredential,
} as const;

export function useDeleteExternal(kind: ExternalKind) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (name: string) => deleters[kind](name),
    onSuccess: (_data, name) => {
      client.removeQueries({ queryKey: externalKeys.detail(kind, name) });
      return refreshAfterWrite(client, externalKeys.list(kind));
    },
  });
}

export function useUpdateConnection(name: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: UpdateConnection) => updateConnection(name, body),
    onSuccess: () =>
      Promise.all([refreshAfterWrite(client, externalKeys.detail("connection", name)), refreshAfterWrite(client, externalKeys.list("connection"))]),
  });
}

/** Write-only: the secrets go to one workspace's data plane; nothing in the cache changes. */
export function usePutConnectionSecrets() {
  return useMutation({
    mutationFn: ({ workspace, name, secrets }: { workspace: string; name: string; secrets: Record<string, string> }) =>
      putConnectionSecrets(workspace, name, secrets),
  });
}

/** A workspace attached to the metastore (MetastoreInfo.workspaces). */
export type AttachedWorkspace = { id: string; name: string };

/**
 * Workspaces whose data plane can hold a connection's secrets: attached to
 * this metastore and joined by the caller (a data token needs MEMBER).
 */
export function useSecretWorkspaces(attached: AttachedWorkspace[]) {
  const mine = useWorkspaces();
  const names = new Set((mine.data ?? []).map((w) => w.name));
  return { workspaces: attached.filter((w) => names.has(w.name)), isPending: mine.isPending };
}
