import { fetchAllPages, http, unwrap } from "../client";
import type {
  ChangeFeed,
  CreateChangeFeed,
  CreateSyncedTable,
  DatabaseInstance,
  PermissionsChange,
  PermissionsList,
  SyncedTable,
} from "../types";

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
