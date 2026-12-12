import { accountLevel, http, unwrap } from "../client";
import type { MetastoreInfo, MetastoreSummary, UpdateMetastore } from "../types";

// Metastores: the summary any caller may read (as the route's workspace),
// and the account console's list, detail and update (ACCOUNT_ADMIN,
// account-level calls).

/** The calling account's metastore: id and name (getMetastoreSummary). */
export async function getMetastoreSummary(): Promise<MetastoreSummary> {
  return unwrap(await http().GET("/2.1/unity-catalog/metastore_summary"));
}

export async function listMetastores(): Promise<MetastoreInfo[]> {
  const data = unwrap(await http().GET("/2.1/unity-catalog/metastores", accountLevel));
  return data.metastores;
}

export async function getMetastore(id: string): Promise<MetastoreInfo> {
  return unwrap(await http().GET("/2.1/unity-catalog/metastores/{id}", { params: { path: { id } }, ...accountLevel }));
}

/** Changes the metastore admin (user or group) or external access. */
export async function updateMetastore(id: string, change: UpdateMetastore): Promise<MetastoreInfo> {
  return unwrap(await http().PATCH("/2.1/unity-catalog/metastores/{id}", { params: { path: { id } }, body: change, ...accountLevel }));
}
