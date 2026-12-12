import { fetchAllPages, http, unwrap } from "../client";
import type { components, paths } from "../schema";
import type {
  ChangeFeed,
  CreateChangeFeed,
  CreateSyncedTable,
  DatabaseInstance,
  PermissionsChange,
  PermissionsList,
  SyncedTable,
} from "../types";
import { gatewayRequest } from "@/lib/gateway/request";

// Operational Postgres of the calling workspace: database instances, synced
// tables (lake -> Postgres), change feeds (Postgres -> lake) and the
// instance ACL. Writes queue data-plane jobs (last_job_id).

export function listDatabaseInstances(): Promise<DatabaseInstance[]> {
  return fetchAllPages(async (page_token) => {
    const data = unwrap(await http().GET("/1.0/lake/database-instances", { params: { query: { page_token } } }));
    return { items: data.database_instances, next: data.next_page_token };
  });
}

export async function createDatabaseInstance(name: string): Promise<DatabaseInstance> {
  return unwrap(await http().POST("/1.0/lake/database-instances", { body: { name } }));
}

export async function getDatabaseInstance(name: string): Promise<DatabaseInstance> {
  return unwrap(await http().GET("/1.0/lake/database-instances/{name}", { params: { path: { name } } }));
}

export async function deleteDatabaseInstance(name: string): Promise<void> {
  unwrap(await http().DELETE("/1.0/lake/database-instances/{name}", { params: { path: { name } } }));
}

export async function getDatabaseInstancePermissions(name: string): Promise<PermissionsList> {
  return unwrap(await http().GET("/1.0/lake/database-instances/{name}/permissions", { params: { path: { name } } }));
}

export async function updateDatabaseInstancePermissions(name: string, changes: PermissionsChange[]): Promise<PermissionsList> {
  return unwrap(
    await http().PATCH("/1.0/lake/database-instances/{name}/permissions", { params: { path: { name } }, body: { changes } }),
  );
}

export function listSyncedTables(instance: string): Promise<SyncedTable[]> {
  return fetchAllPages(async (page_token) => {
    const data = unwrap(
      await http().GET("/1.0/lake/synced-tables", { params: { query: { database_instance: instance, page_token } } }),
    );
    return { items: data.synced_tables, next: data.next_page_token };
  });
}

export async function createSyncedTable(body: CreateSyncedTable): Promise<SyncedTable> {
  return unwrap(await http().POST("/1.0/lake/synced-tables", { body }));
}

export async function refreshSyncedTable(id: string): Promise<SyncedTable> {
  return unwrap(await http().POST("/1.0/lake/synced-tables/{id}/refresh", { params: { path: { id } } }));
}

/** Returns the id of the job that drops the Postgres table. */
export async function deleteSyncedTable(id: string): Promise<string> {
  return unwrap(await http().DELETE("/1.0/lake/synced-tables/{id}", { params: { path: { id } } })).cleanup_job_id;
}

export function listChangeFeeds(instance: string): Promise<ChangeFeed[]> {
  return fetchAllPages(async (page_token) => {
    const data = unwrap(
      await http().GET("/1.0/lake/change-feeds", { params: { query: { database_instance: instance, page_token } } }),
    );
    return { items: data.change_feeds, next: data.next_page_token };
  });
}

export async function createChangeFeed(body: CreateChangeFeed): Promise<ChangeFeed> {
  return unwrap(await http().POST("/1.0/lake/change-feeds", { body }));
}

export async function refreshChangeFeed(id: string): Promise<ChangeFeed> {
  return unwrap(await http().POST("/1.0/lake/change-feeds/{id}/refresh", { params: { path: { id } } }));
}

/** Returns the id of the job that drops the replication slot and publication. */
export async function deleteChangeFeed(id: string): Promise<string> {
  return unwrap(await http().DELETE("/1.0/lake/change-feeds/{id}", { params: { path: { id } } })).cleanup_job_id;
}

// Phase 8: stop / start, backups, and
// short-lived Postgres logins. The login comes from the data plane's query
// gateway with a data token (generateDatabaseCredential), never from the
// control plane, and is never cached or stored by the console.

export type DatabaseBackup = components["schemas"]["DatabaseBackup"];
export type SetInstanceState = paths["/1.0/lake/database-instances/{name}/state"]["post"]["requestBody"]["content"]["application/json"];
export type InstanceCapacity = NonNullable<SetInstanceState["capacity"]>;
export type DatabaseCredential =
  paths["/1.0/lake/database-instances/{name}/credentials"]["post"]["responses"]["200"]["content"]["application/json"];

export const INSTANCE_CAPACITIES: readonly InstanceCapacity[] = ["CU_1", "CU_2", "CU_4", "CU_8"];

/**
 * Whether an instance is stopped. DatabaseInstance.state lists only
 * PROVISIONING and AVAILABLE although setDatabaseInstanceState stops an
 * instance (a contract gap); a server that reports STOPPED is read as stopped.
 */
export function isInstanceStopped(instance: DatabaseInstance): boolean {
  return (instance.state as string) === "STOPPED";
}

/** Capacity of the instance when the server reports one (not in DatabaseInstance yet). */
export function instanceCapacity(instance: DatabaseInstance): string | null {
  const capacity = (instance as DatabaseInstance & { capacity?: unknown }).capacity;
  return typeof capacity === "string" ? capacity : null;
}

/** CAN_MANAGE: stops or starts the instance; `capacity` resizes it on start. */
export async function setDatabaseInstanceState(name: string, body: SetInstanceState): Promise<DatabaseInstance> {
  return unwrap(await http().POST("/1.0/lake/database-instances/{name}/state", { params: { path: { name } }, body }));
}

export async function listDatabaseBackups(name: string): Promise<DatabaseBackup[]> {
  return unwrap(await http().GET("/1.0/lake/database-instances/{name}/backups", { params: { path: { name } } })).backups;
}

/** CAN_MANAGE: takes a backup now; returns it running. */
export async function createDatabaseBackup(name: string): Promise<DatabaseBackup> {
  return unwrap(await http().POST("/1.0/lake/database-instances/{name}/backups", { params: { path: { name } } }));
}

/** A Postgres login valid for at most an hour, issued by the data plane (CAN_USE). */
export function generateDatabaseCredential(workspace: string, name: string): Promise<DatabaseCredential> {
  return gatewayRequest<DatabaseCredential>(workspace, `/1.0/lake/database-instances/${encodeURIComponent(name)}/credentials`, {
    method: "POST",
  });
}
