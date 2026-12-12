import { accountLevel, http, unwrap } from "../client";
import type { Account, AccountWorkspace, DataPlaneRegistration, DataPlanes, WorkspaceMembers } from "../types";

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

// Tenancy (phase 5): the calling account's summary and its data-plane
// registrations (business-spec tenancy.data_planes).

/** The calling account: name, mode, status, quotas and usage. */
export async function getAccountSummary(): Promise<Account> {
  return unwrap(await http().GET("/1.0/lake/account", accountLevel));
}

export async function listDataPlaneRegistrations(): Promise<DataPlaneRegistration[]> {
  const data = unwrap(await http().GET("/1.0/lake/account/data-planes/registrations", accountLevel));
  return data.data_planes;
}

export type RegisterDataPlane = {
  name: string;
  agentIdentity: string;
  /** Base URL of the plane's query gateway (DataToken.gateway_url of its workspaces). */
  gatewayUrl?: string | null;
  /** Base URL of the plane's AI gateway (DataToken.ai_gateway_url). */
  aiGatewayUrl?: string | null;
};

/** Hybrid accounts only; the first agent identity is the CN of its client certificate. */
export async function registerDataPlane({ name, agentIdentity, gatewayUrl, aiGatewayUrl }: RegisterDataPlane): Promise<DataPlaneRegistration> {
  const body = {
    name,
    agent_identity: agentIdentity,
    ...(gatewayUrl ? { gateway_url: gatewayUrl } : {}),
    ...(aiGatewayUrl ? { ai_gateway_url: aiGatewayUrl } : {}),
  };
  return unwrap(await http().POST("/1.0/lake/account/data-planes/registrations", { body, ...accountLevel }));
}

/** Adds or revokes agent identities; a revoked identity is never accepted again. */
export async function updateDataPlaneAgents(id: string, change: { add?: string[]; revoke?: string[] }): Promise<DataPlaneRegistration> {
  return unwrap(
    await http().POST("/1.0/lake/account/data-planes/registrations/{id}/agents", { params: { path: { id } }, body: change, ...accountLevel }),
  );
}
