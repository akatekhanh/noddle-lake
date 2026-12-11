import { accountLevel, http, unwrap } from "../client";
import type { AccountWorkspace, DataPlanes, WorkspaceMembers } from "../types";

// Account console reads (ACCOUNT_ADMIN only): every workspace with member
// counts and its members, and the data-plane agents. Account-level calls.

export async function listAccountWorkspaces(): Promise<AccountWorkspace[]> {
  const data = unwrap(await http().GET("/1.0/lake/account/workspaces", accountLevel));
  return data.workspaces;
}

/** Members of any workspace, whether or not the account admin is one of them. */
export async function listAccountWorkspaceMembers(id: string): Promise<WorkspaceMembers> {
  return unwrap(await http().GET("/1.0/lake/account/workspaces/{id}/members", { params: { path: { id } }, ...accountLevel }));
}

export async function getDataPlanes(): Promise<DataPlanes> {
  return unwrap(await http().GET("/1.0/lake/account/data-planes", accountLevel));
}
