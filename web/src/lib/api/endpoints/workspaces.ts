import { accountLevel, fetchAllPages, fetchAllScim, http, unwrap } from "../client";
import type { CurrentPrincipal, PermissionsChange, ProductId, ScimGroup, Workspace, WorkspaceMembers } from "../types";

// Workspaces and account groups. These are account-level calls: they never
// carry the route's workspace, so they work from any console and from a
// workspace the caller cannot enter.

export function listWorkspaces(): Promise<Workspace[]> {
  return fetchAllPages(async (page_token) => {
    const data = unwrap(await http().GET("/1.0/lake/workspaces", { params: { query: { page_token } }, ...accountLevel }));
    return { items: data.workspaces, next: data.next_page_token };
  });
}

/**
 * Creates a workspace. `dataPlaneId` is required in hybrid accounts and
 * absent elsewhere (tenancy.data_planes); past a quota the call is
 * RESOURCE_EXHAUSTED (429) and creates nothing.
 */
export async function createWorkspace(name: string, dataPlaneId?: string): Promise<Workspace> {
  const body = dataPlaneId ? { name, data_plane_id: dataPlaneId } : { name };
  return unwrap(await http().POST("/1.0/lake/workspaces", { body, ...accountLevel }));
}

export async function listWorkspaceMembers(id: string): Promise<WorkspaceMembers> {
  return unwrap(await http().GET("/1.0/lake/workspaces/{id}/members", { params: { path: { id } }, ...accountLevel }));
}

export function listGroups(): Promise<ScimGroup[]> {
  return fetchAllScim((startIndex) =>
    http()
      .GET("/2.0/preview/scim/v2/Groups", { params: { query: { count: 200, startIndex } }, ...accountLevel })
      .then(unwrap),
  );
}

/** The caller: account admin flag and the workspaces it is a MEMBER of, with its level in each. */
export async function getCurrentPrincipal(): Promise<CurrentPrincipal> {
  return unwrap(await http().GET("/1.0/lake/me", accountLevel));
}

/**
 * The products enabled for the route's workspace (getCurrentPrincipal as
 * the calling workspace, business-spec products). The one getCurrentPrincipal
 * call that carries the route workspace; absent products mean [lakehouse].
 */
export async function getWorkspaceProducts(): Promise<ProductId[] | null> {
  const me = unwrap(await http().GET("/1.0/lake/me"));
  return me.products ?? null;
}

/** Add or remove MEMBER / WORKSPACE_ADMIN per principal (a user or a group name). */
export async function updateWorkspaceMembers(id: string, changes: PermissionsChange[]): Promise<WorkspaceMembers> {
  return unwrap(
    await http().PATCH("/1.0/lake/workspaces/{id}/members", { params: { path: { id } }, body: { changes }, ...accountLevel }),
  );
}
