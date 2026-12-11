import { accountLevel, fetchAllPages, http, unwrap } from "../client";
import type { CurrentPrincipal, PermissionsChange, ScimGroup, Workspace, WorkspaceMembers } from "../types";

// Workspaces and account groups. These are account-level calls: they never
// carry the route's workspace, so they work from any console and from a
// workspace the caller cannot enter.

export function listWorkspaces(): Promise<Workspace[]> {
  return fetchAllPages(async (page_token) => {
    const data = unwrap(await http().GET("/1.0/lake/workspaces", { params: { query: { page_token } }, ...accountLevel }));
    return { items: data.workspaces, next: data.next_page_token };
  });
}

export async function createWorkspace(name: string): Promise<Workspace> {
  return unwrap(await http().POST("/1.0/lake/workspaces", { body: { name }, ...accountLevel }));
}

export async function listWorkspaceMembers(id: string): Promise<WorkspaceMembers> {
  return unwrap(await http().GET("/1.0/lake/workspaces/{id}/members", { params: { path: { id } }, ...accountLevel }));
}

export async function listGroups(): Promise<ScimGroup[]> {
  const data = unwrap(await http().GET("/2.0/preview/scim/v2/Groups", { params: { query: { count: 200 } }, ...accountLevel }));
  return data.Resources ?? [];
}

/** The caller: account admin flag and the workspaces it is a MEMBER of, with its level in each. */
export async function getCurrentPrincipal(): Promise<CurrentPrincipal> {
  return unwrap(await http().GET("/1.0/lake/me", accountLevel));
}

/** Add or remove MEMBER / WORKSPACE_ADMIN per principal (a user or a group name). */
export async function updateWorkspaceMembers(id: string, changes: PermissionsChange[]): Promise<WorkspaceMembers> {
  return unwrap(
    await http().PATCH("/1.0/lake/workspaces/{id}/members", { params: { path: { id } }, body: { changes }, ...accountLevel }),
  );
}
