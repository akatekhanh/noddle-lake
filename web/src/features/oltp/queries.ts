import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { catalogKeys } from "@/features/catalog/queries";
import { listSchemas, listTables } from "@/lib/api/endpoints/catalog";
import {
  createChangeFeed,
  createDatabaseInstance,
  createSyncedTable,
  deleteChangeFeed,
  deleteDatabaseInstance,
  deleteSyncedTable,
  getDatabaseInstancePermissions,
  listChangeFeeds,
  listDatabaseInstances,
  listSyncedTables,
  refreshChangeFeed,
  refreshSyncedTable,
  updateDatabaseInstancePermissions,
} from "@/lib/api/endpoints/oltp";
import { refreshAfterWrite } from "@/lib/api/query-client";
import type { CreateChangeFeed, CreateSyncedTable, PermissionsChange, PermissionsList } from "@/lib/api/types";

// Query keys and hooks of the Databases (oltp) area, per workspace. Writes
// queue data-plane jobs; rows track their last job (use-tracked-job.ts) and
// refresh their list when it finishes.
export const oltpKeys = {
  all: (ws: string) => ["oltp", ws] as const,
  instances: (ws: string) => ["oltp", ws, "instances"] as const,
  synced: (ws: string, instance: string) => ["oltp", ws, "instance", instance, "synced"] as const,
  feeds: (ws: string, instance: string) => ["oltp", ws, "instance", instance, "feeds"] as const,
  acl: (ws: string, instance: string) => ["oltp", ws, "instance", instance, "acl"] as const,
  job: (ws: string, id: string) => ["oltp", ws, "job", id] as const,
};

function useWs(): string {
  return useWorkspaceRoute().workspace.id;
}

export function useInstances() {
  const ws = useWs();
  return useQuery({ queryKey: oltpKeys.instances(ws), queryFn: listDatabaseInstances });
}

export function useCreateInstance() {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({ mutationFn: createDatabaseInstance, onSuccess: () => refreshAfterWrite(client, oltpKeys.instances(ws)) });
}

export function useDeleteInstance() {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({ mutationFn: deleteDatabaseInstance, onSuccess: () => refreshAfterWrite(client, oltpKeys.instances(ws)) });
}

export function useSyncedTables(instance: string) {
  const ws = useWs();
  return useQuery({ queryKey: oltpKeys.synced(ws, instance), queryFn: () => listSyncedTables(instance) });
}

export function useChangeFeeds(instance: string) {
  const ws = useWs();
  return useQuery({ queryKey: oltpKeys.feeds(ws, instance), queryFn: () => listChangeFeeds(instance) });
}

/** Any write to an instance's synced tables or feeds: refresh that list. */
function useInstanceWrite<V, R>(instance: string, list: "synced" | "feeds", write: (vars: V) => Promise<R>) {
  const ws = useWs();
  const client = useQueryClient();
  return useMutation({ mutationFn: write, onSuccess: () => refreshAfterWrite(client, oltpKeys[list](ws, instance)) });
}

export function useCreateSyncedTable(instance: string) {
  return useInstanceWrite(instance, "synced", (body: Omit<CreateSyncedTable, "database_instance">) =>
    createSyncedTable({ ...body, database_instance: instance }),
  );
}

export function useRefreshSyncedTable(instance: string) {
  return useInstanceWrite(instance, "synced", refreshSyncedTable);
}

export function useDeleteSyncedTable(instance: string) {
  return useInstanceWrite(instance, "synced", deleteSyncedTable);
}

export function useCreateChangeFeed(instance: string) {
  return useInstanceWrite(instance, "feeds", (body: Omit<CreateChangeFeed, "database_instance">) =>
    createChangeFeed({ ...body, database_instance: instance }),
  );
}

export function useRefreshChangeFeed(instance: string) {
  return useInstanceWrite(instance, "feeds", refreshChangeFeed);
}

export function useDeleteChangeFeed(instance: string) {
  return useInstanceWrite(instance, "feeds", deleteChangeFeed);
}

/** The instance ACL (needs CAN_MANAGE) and how the ACL panel writes it. */
export function useInstanceAcl(instance: string) {
  const ws = useWs();
  const client = useQueryClient();
  const acl = useQuery({ queryKey: oltpKeys.acl(ws, instance), queryFn: () => getDatabaseInstancePermissions(instance) });
  const writer = {
    update: (changes: PermissionsChange[]) => updateDatabaseInstancePermissions(instance, changes),
    onUpdated: (data: PermissionsList) => client.setQueryData(oltpKeys.acl(ws, instance), data),
  };
  return { acl, writer };
}

// Lake table picker lists (shared cache with the catalog explorer).
export function usePickerSchemas(catalog: string) {
  return useQuery({ queryKey: catalogKeys.schemas(catalog), queryFn: () => listSchemas(catalog), enabled: catalog !== "" });
}

export function usePickerTables(catalog: string, schema: string) {
  return useQuery({
    queryKey: catalogKeys.tables(catalog, schema),
    queryFn: () => listTables(catalog, schema),
    enabled: catalog !== "" && schema !== "",
  });
}
